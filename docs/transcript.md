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
| Pi | the session file path jonggrang's Pi extension reports (`session_file`) | that file, normally `~/.pi/agent/sessions/--<cwd>--/<time>_<id>.jsonl` |
| opencode, others | | not supported (`Unsupported`, see [Why not opencode](#why-not-opencode)) |

`<claude home>` is `$CLAUDE_CONFIG_DIR`, else `~/.claude`. `<codex home>` is
`$CODEX_HOME`, else `~/.codex`. An id must be letters, digits, `-` or `_`
and must not start with `-`, so it cannot climb out of the folder. A Pi
session is read only through its recorded path: its file name carries the
session's start time, so an id alone cannot name it without scanning.

### Why not opencode

opencode keeps its sessions in a SQLite database
(`~/.local/share/opencode/opencode.db`), not in a log file. Its schema is
still moving fast: dozens of migrations in a year, two parallel sets of
message tables (`message`/`part` and the event-sourced
`session_message`/`session_part`), and a migration that wiped the newer set.
A reader pinned to one schema would break silently on the next opencode
release, so opencode agents report `supported: false`. Jonggrang still
records their session id (from the plugin's hook payloads), so a reader can
be added once the schema settles.

## Events

Each event is a JSON object:

| Field | Meaning |
|---|---|
| `id` | stable across reads: the log line's `uuid` (Claude), its entry `id` (Pi) or `@<byte offset of the line>` (Codex), then `#<n>` for the n-th event of that line |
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

Pi (`type` of each line, then `message.role`):

- `message` / `user` text → `user` (images skipped).
- `message` / `assistant`: text blocks → `assistant`; each `toolCall` block
  → `tool_use`; an `errorMessage` (the model call failed) → `system`.
- `message` / `toolResult` → `tool_result`, `ok` is `false` when `isError`
  is set.
- `message` / `bashExecution` (a `!command` the user ran) → a `tool_use`
  named `bash` and its `tool_result` (`ok` is `false` for a non-zero exit
  code or a cancelled command).
- `custom_message` and `message` / `custom` (context an extension, such as
  jonggrang's, shows the model) → `system`.
- Skipped: thinking blocks, the system prompt, branch and compaction
  summaries, and the `session` header, `model_change`,
  `thinking_level_change`, `compaction`, `context_edit` and `custom` lines.
  Pi can branch a session in place; the reader follows the file in order,
  so events of an abandoned branch stay in the transcript.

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
  parse, how many of its events were already returned (one Claude or Pi line
  can hold several), and the last event's id. Its string form is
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
