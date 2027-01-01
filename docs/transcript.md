# Agent transcripts

An agent's transcript is what its harness logged for its session: the
prompts it got, its replies, the tools it called and what came back. The
reader lives in `jg_hook::transcript` and turns that log into structured,
redacted events with a cursor, so a client can show "what is this agent
doing" and then follow only the new lines. The operator tool that exposes it
is `agent_transcript` (see the [API reference](api.md) once it is listed
there).

## Which file is read

Jonggrang's hooks record each agent's harness session in the ledger (see
[Teams](teams.md), "Automatic resume"). The reader opens only the file that
recorded session names; it never scans the harness's folders for other
sessions.

| Harness | Recorded session | Log file |
|---|---|---|
| Claude Code | session id + project root | `<claude home>/projects/<root>/<id>.jsonl`, where `<root>` is the project path with every character that is not an ASCII letter or digit replaced by `-` |
| Codex | session id | `<codex home>/sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`, the one file whose name ends in exactly `-<id>.jsonl` |
| Claude Code, Codex | a session file path | that file (an absolute `.jsonl` path) |
| Pi, opencode, others | | not supported (`Unsupported`) |

`<claude home>` is `$CLAUDE_CONFIG_DIR`, else `~/.claude`. `<codex home>` is
`$CODEX_HOME`, else `~/.codex`. An id must be letters, digits, `-` or `_`
and must not start with `-`, so it cannot climb out of the folder.

## Events

Each event is a JSON object:

| Field | Meaning |
|---|---|
| `id` | stable across reads: the log line's `uuid` (Claude) or `@<byte offset of the line>` (Codex), then `#<n>` for the n-th event of that line |
| `ts` | the line's timestamp, when it has one |
| `kind` | `user`, `assistant`, `tool_use`, `tool_result`, `permission_request` or `system` |
| `text` | the text, redacted and capped |
| `truncated` | `true` when `text` was cut (absent otherwise) |
| `name`, `input_summary` | `tool_use` only: the tool and its main argument |
| `ok`, `summary` | `tool_result` only: success and the first line of the output |
| `text` (again) | `permission_request` only: a one-line form of the request (the event's `text` field carries it) |

Example:

```json
{"id": "a1#1", "ts": "2027-01-01T10:00:01Z", "kind": "tool_use",
 "name": "Bash", "input_summary": "cargo build", "text": "Bash: cargo build"}
```

### What becomes an event

Claude Code (`type` of each line):

- `user` text → `user`; a slash-command echo or local command output
  (`<command-name>`, `<local-command-…>`) → `system`.
- `assistant` text → `assistant`; each `tool_use` block → `tool_use`.
- `tool_result` blocks (in user lines) → `tool_result`, `ok` is `false` when
  `is_error` is set.
- `system` lines → `system`, or `permission_request` when the subtype or text
  is a permission prompt. Claude Code seldom logs permission prompts in its
  transcript; its Notification hook is the reliable signal.
- Skipped: thinking blocks, `isMeta`, `isSidechain` and compact-summary
  lines, and every other line type (`summary`, `file-history-snapshot` …).

Codex (`type` / `payload.type`):

- `response_item` / `message`: `user` and `assistant`; developer and system
  messages and the context Codex injects (`<environment_context>`,
  `<user_instructions>`, AGENTS.md instructions) are skipped.
- `function_call`, `custom_tool_call`, `local_shell_call` → `tool_use`
  (`bash -lc <script>` shows the script; an `apply_patch` shows its files).
- `function_call_output`, `custom_tool_call_output` → `tool_result`, `ok` is
  `false` for a non-zero `exit_code`.
- `event_msg` / `exec_approval_request`, `apply_patch_approval_request` →
  `permission_request`; `error` → `system`.
- Skipped: `reasoning`, `session_meta`, `turn_context`, token counts and the
  `event_msg` echoes of messages.

### Redaction and caps

Every text, tool input summary and result summary goes through jonggrang's
secrets filter (the one that cleans tool output, see
[Security](security.md)) before it is returned. `text` is capped at 4 KiB
(cut at a character boundary, ending in `…`, `truncated: true`); summaries at
200 bytes. A tool input summary is the main argument only: a file path, the
first line of a command, a pattern, a URL or a query.

## Cursor and paging

`read(file, after, limit)` returns a page: `events`, a `cursor`, `more` (the
limit was reached and more lines wait) and `reset`.

- The cursor is `{offset, skip, id}`: the byte offset of the next line to
  parse, how many of its events were already returned (one Claude line can
  hold several), and the last event's id. Its string form is
  `<offset>.<skip>`.
- A read seeks to the offset and parses only what follows, so following a
  200 MB log costs only its new bytes.
- Only complete lines are parsed. A partial last line (the harness is still
  writing it) is left for the next read.
- A cursor past the end of the file (the log was rewritten) restarts from the
  beginning and sets `reset: true`.
- `limit` is clamped to 1–1000 (default 200).

## Watching for growth

`Watch` is a cheap stat poll on the log file for push updates: `poll()`
returns `Grew {from, to}`, `Reset` (the file got shorter), `Missing` or
`None`; `wait(timeout, interval)` polls until something changes. On `Grew`,
read with the last cursor.
