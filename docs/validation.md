# Jonggrang — Independent validation

> A record of the build of 2026-12-22, kept as it was written. Many findings
> and gaps below were fixed since: Bash writes into another task's lease are
> caught (LEASE VIOLATION), Bash reads of `.env` files are
> blocked, and dead agents' tasks are reclaimed. For current behaviour see
> [Guards](guards.md) and the [threat model](threat-model.md).

**Verdict: READY FOR DEMO** (with one high-severity caveat: two `task done` calls finishing at the same moment collide on `.git/index.lock`; see D1).

I validated release binary `target/release/jonggrang` (built 2026-12-22 13:42:59; copied to the scratchpad as `jg`, sha256 prefix `6a5722fc6c46f9bc`). `crates/jg-cli/src/orchestrate.rs` changed at 13:43:48, after that build, so the binary does not include that edit. I black-box tested every item in temp git repos under `/tmp/claude-1001/s/507766962108/scratchpad/validator/p-*`. I did not start herdr or any real agent.

## Summary checklist

| # | Item (architecture.md) | Status | Evidence |
|---|---|---|---|
| 1 | `cargo test --workspace` | PASS | 108 passed, 0 failed, 1 ignored |
| 2 | `cargo clippy --workspace --all-targets -D warnings` | PASS | exit 0, 0 warnings |
| 3 | State in `.jonggrang/state.db` (WAL), `.jonggrang/` git-ignored | PASS | `init` writes `.gitignore` entry; `jg-core/src/lib.rs:303` |
| 4 | Identity env JG_ROOT/JG_AGENT/JG_ROLE/JG_KIND(/HERDR_PANE_ID) | PASS | `orchestrate.rs:226-239` sets them; hook and MCP read them; pane id taken from `HERDR_PANE_ID` on session_start (`decide.rs:595`) |
| 5 | Lifecycle queued→claimed→running(first edit)→done / review / blocked→retry→queued | PASS | p-flow: first Edit hook turns `ta` from claimed to running; gate fail moves it to review; `retry` moves it to queued; `next` claims it again; done |
| 6 | ready = queued and all deps done | PASS | p-route: `tdep` (dep `tp`) is not offered |
| 7 | `next`: oldest ready task, role + kind routing, no overlap with held leases | PASS | p-route: claude agent skips the `agent: pi` task; reviewer gets the reviewer task; p-race: `src/a/**` not given while `src/**` is held |
| 8 | `next` claim + lease acquired atomically in one transaction | PASS | 20 parallel `task next` processes, 10 rounds: exactly 1 claim and 1 lease each round, no errors; 20 agents × 5 tasks: each task claimed once |
| 9 | `next` refused when agent already has a task | PASS | CLI prints "already has tb; finish it first" |
| 10 | `done` refused when gate fails (→ review, output in note) | PASS | p-flow: exit 1, status review, leases released |
| 11 | `done` refused when context > 0.85 | REMOVED | Removed by decision 2026-12-22 (harness compacts; the gate deadlocked agents). Was: | Pi `context_used:0.9` → "refused: context 90% > 85%: compact first"; MCP `heartbeat` 0.95 → task_done refused |
| 12 | `done` refused with unread link messages | PASS | CLI and MCP both refuse and show the pi-link batch |
| 13 | `done` by non-assignee refused | PASS | "task ta is assigned to w1, not w2" (exit 1) |
| 14 | Leases released on done / review / blocked / retry | PASS | `lease list` after each transition |
| 15 | lease-guard blocks Edit/Write of a path leased by another task, names owner, suggests `link_send` | PASS | message names task and holder |
| 16 | lease-guard path tricks: `./`, absolute, `..`, `//`, `/./`, cwd in subdir, cwd outside root, symlinked directory, symlink from outside root | PASS | all denied (p-base) |
| 17 | lease-guard via MultiEdit / NotebookEdit / Write; Pi `edit`/`write` with `@` prefix | PASS | all denied |
| 18 | lease-guard: symlink **file** inside own lease pointing into another lease | **FAIL** | D2 |
| 19 | Auto-extend unleased path; atomic under concurrency | PASS | 10 files × 2 agents in parallel: exactly one allow per file |
| 20 | Edit without a current task blocked | PASS | "you have no current task…" |
| 21 | change-capture: base stored on first touch only | PASS | second Edit after file change kept the original base (`-a +A`) |
| 22 | `jonggrang diff <task>` | PASS | unified diff of modified, new and Unicode/`[1]` paths; unknown task → exit 1 |
| 23 | `done` commits only the task's touched paths | PASS | p-flow: commit has 3 touched files; dirty README.md and src/b/y.rs stay unstaged |
| 24 | Commit when tasks finish concurrently | **FAIL** | D1 |
| 25 | Link bus: send / inbox / list, durable until ack, pi-link wording | PASS | `[Link: N message(s) received]` + `From "w1":` blocks |
| 26 | Delivery: inbox-inject on post_tool and prompt_submit | PASS | Claude `additionalContext` with batch; messages acked once |
| 27 | Delivery: stop blocks and shows batch | PASS | blocks even with `stop_hook_active:true`, then lets the stop through (no loop) |
| 28 | Delivery: idle agent → herdr `agent.prompt` | PARTIAL | code present (`jg-cli/src/link.rs:19-66`, watch loop `orchestrate.rs:434`), not run (herdr off-limits) |
| 29 | block-secret-commands | PARTIAL | env/printenv/set/export -p, `$HOME/.ssh/id_rsa`, `~/.aws/credentials`, `echo $AWS_SECRET_ACCESS_KEY` denied; `cat .env`, `base64 .env`, eval/base64 obfuscation allowed (same as the JavaScript line, see Gaps) |
| 30 | block-sensitive-files (Read/Edit/Write/Grep/Glob) | PASS | `.env` not ignored, `~/.ssh/id_rsa`, Grep glob `*.pem`, symlink `notes.txt → .env` denied; `.env.example` allowed |
| 31 | sanitize-output (post_tool) | PASS | AKIA key → warning with redacted text (Claude and Pi) |
| 32 | commit-convention | PARTIAL | agent commit (Co-authored-by) missing fields is denied, including `cd x && git commit`; `git -C . commit` bypasses it (D5) |
| 33 | agent-first: lead may only edit `.jonggrang/` | PARTIAL | `src/x.rs` and `.jonggrang/../src/x.rs` denied; symlink under `.jonggrang/` bypasses it (D2) |
| 34 | context-gate on spawn (Task/Agent) and on `done` | REMOVED | Removed by decision 2026-12-22 (harness compacts). Was: | Task tool denied at 90% |
| 35 | stop-gate: unread / running task / stray `.md` | PASS | all three block; `stop_hook_active:true` skips task and `.md` checks |
| 36 | report-state heartbeat on all events | PARTIAL | heartbeat on post_tool, prompt_submit, stop and session_start; not on pre_tool (D12) |
| 37 | no-worktree (`git worktree add`, incl. `git -C . worktree add`) | PASS | denied |
| 38 | Hook robustness: bad JSON, empty stdin, unknown event or kind | PASS | fails open, exit 0, note on stderr; about 7 ms per hook |
| 39 | Claude installer (`.claude/settings.json` hooks + `.mcp.json`) | PASS | idempotent across 2 runs; keeps existing user hooks, permissions and other MCP servers |
| 40 | Pi installer (`.pi/extensions/jonggrang.ts`) + Pi payload normalisation | PARTIAL | file installed; the hook side handles Pi payloads correctly; not run inside a real Pi |
| 41 | MCP server (stdio JSON-RPC) | PASS | initialize (echoes 2025-06-18 / 2024-11-05), tools/list (13 tools, all with inputSchema), tools/call task_next/current/done/link_*; unknown tool -32602, unknown method -32601, bad JSON -32700, ping; worker `task_add` refused |
| 42 | Plan import (YAML list or `{tasks:}`), validation | PARTIAL | missing dep, self dep, bad glob, bad role, empty title, not-YAML all rejected; import is not atomic, forward refs are rejected, unknown fields are ignored (D3, D4) |
| 43 | Unicode paths | PASS | leases, diff and commit work for `src/ünï/**`, `src/日本/**` |
| 44 | Barrier: full suites when no lease held (M4) | FAIL / missing | no implementation found (`grep -ri barrier crates` → tests only) |

## Defects (by severity)

### D1 — HIGH: concurrent `task done` fails on `.git/index.lock`
- **Repro** (p-par2): two tasks, each with one touched file and no gate. Run both `done` calls at once: `jg task done --agent w1 & jg task done --agent w2 & wait`.
- **Expected:** both tasks done, two commits.
- **Actual:** the race failed in 15 of 15 rounds. One call fails with `error: git add -A -- m2/f.rs failed: fatal: Unable to create '.../.git/index.lock': File exists.` With 8 parallel calls, 6 failed and 3 files were left staged (`A m2/f.rs` …). The failed tasks stay `running`, and the agent must run `done` again, which re-runs the whole gate. A re-run then succeeds. Any `git` command an agent runs in Bash at that moment causes the same failure.
- **Suspected:** `crates/jg-core/src/gate.rs:248-291` (`commit_paths`) has no cross-process lock and no retry on index.lock. `crates/jg-core/src/lib.rs:681-689` returns Err after the gate has already passed.

### D2 — MEDIUM: symlinked file bypasses lease-guard and agent-first
- **Repro** (p-base): w1 holds `src/a/**` and w2 holds `src/b/**`. Run `ln -s ../b/y.rs src/a/link.rs`, then send a PreToolUse Edit with `{"file_path":"src/a/link.rs"}` for w1.
- **Expected:** deny, because the write lands in `src/b/y.rs`, which tb leases.
- **Actual:** allowed (empty output, exit 0). Lead variant: `ln -s ../src/… .jonggrang/evil.rs`, then a lead Edit of `.jonggrang/evil.rs` is allowed.
- **Suspected:** `crates/jg-hook/src/decide.rs:337-361`. `canon_dir_part` does not resolve the final component on purpose, so `rel_to_root` keys on the link path. The fix is to check both the link path and the `canonicalize`d target. A symlinked directory is already handled correctly.

### D3 — MEDIUM: plan import is order-dependent and not atomic
- **Repro:** import `- {id: f1, title: F1, deps: [f2]}` followed by `- {id: f2, title: F2}`. Separately, import `- {id: p1, title: P1}` followed by `- {id: p2, title: P2, deps: [zzz]}`.
- **Expected:** forward references within one file resolve; an invalid plan adds nothing.
- **Actual:** the first plan fails with `dependency f2 does not exist`. The second adds p1 to the board, then fails with exit 1. Cycles happen to be rejected only as a side effect of the ordering rule.
- **Suspected:** `crates/jg-cli/src/task.rs:54-62` calls `add_task` once per item (separate transactions); `crates/jg-core/src/lib.rs:479-486` checks deps against the database only.

### D4 — MEDIUM-LOW: unknown plan fields are silently ignored
- **Repro:** import `- {id: u1, title: U, pathz: ["x"]}`.
- **Expected:** rejected.
- **Actual:** the task is imported with no paths, so it holds no leases and every edit auto-extends.
- **Suspected:** `crates/jg-proto/src/lib.rs:120` `NewTask` lacks `#[serde(deny_unknown_fields)]`.

### D5 — LOW: `git -C <dir> commit` skips commit-convention
- **Repro:** run `git -C . commit -m "feat: x\n\nCo-authored-by: a <a@b>"` through Bash pre_tool.
- **Expected:** deny (fields missing).
- **Actual:** allowed. `git commit …` and `cd src && git commit …` are denied.
- **Suspected:** `crates/jg-hook/src/security.rs:227` uses `^git\s+commit` (the JavaScript line behaves the same).

### D6 — LOW: `link send` swallows a trailing `--agent`
- **Repro:** `jg link send w2 please check --agent w1`.
- **Expected:** a message from w1.
- **Actual:** the message comes from `"human"`, and its body is `please check --agent w1`.
- **Suspected:** `crates/jg-cli/src/main.rs:159` (`trailing_var_arg` + `allow_hyphen_values`). The Pi extension is not affected because it uses env.

### D7 — LOW: messages to unknown agents are accepted
- **Repro:** `jg link send --agent w1 ghost hello`.
- **Expected:** error, or at least a warning.
- **Actual:** exit 0, "queued". The message is never delivered.
- **Suspected:** `crates/jg-cli/src/link.rs:67-75` and `crates/jg-mcp/src/lib.rs:415-422`.

### D8 — LOW: unusable tasks are accepted
- **Repro:** `jg task add --title x --agent codex`; plan `paths: ["/etc/**"]`; plan `paths: ["../**"]`; plan `id: "a b;rm"`.
- **Expected:** each one rejected.
- **Actual:** all are accepted. The codex task can never be claimed, and absolute or `..` globs can never match a root-relative path.
- **Suspected:** `crates/jg-core/src/lib.rs:432-444`.

### D9 — LOW: duplicate ids in one plan
- **Repro:** a plan with two tasks that both have `id: d1`.
- **Actual:** the second task is silently reported as "already on the board".
- **Suspected:** `crates/jg-cli/src/task.rs:55-59`.

### D10 — LOW: `task done` by a non-assignee consumes the caller's inbox
- **What:** the CLI takes and acks the caller's unread batch before `finish` checks the assignee. Without `--json`, it also prints the `… gate:` line before refusing.
- **Suspected:** `crates/jg-cli/src/task.rs:231-251`.

### D11 — LOW-MEDIUM: Claude context estimate assumes a 200k window
- **What:** usage is computed as tokens / 200 000. On a 1M-context model, 170k tokens (17% real use) already counts as over 85%, so `done` and spawning were wrongly blocked. (Since 2026-12-22 context use only colors the board; nothing is blocked.)
- **Fixed (2027-01-01):** each agent's budget is its model's window (reported, `[1m]` id, or stepped up to 1M past 200k) unless `context_budget` / `JG_CONTEXT_WINDOW` is set ([Context budget](config.md#context-budget)).
- **Suspected:** `crates/jg-hook/src/identity.rs:195`.

### D12 — VERY LOW: report-state does not heartbeat on pre_tool
- **Suspected:** `crates/jg-hook/src/decide.rs:125-227`. The spec lists "all" events.

## Gaps vs spec (missing or out of scope, not bugs)

- **Bash writes are not lease-enforced or captured.** `sed -i s/b/B/ src/b/y.rs`, `echo x > src/b/y.rs` and `cp` into another task's lease are all allowed. Those edits also skip change-capture, so they are missing from `diff` and from the task commit. The spec only names Edit/Write, but this is the largest practical hole in "no worktrees".
- **Bash secret reads of `.env`** (`cat .env`, `base64 .env`, `python -c open('.env')`, `eval "$(… | base64 -d)"`) are not blocked. This matches the JavaScript line (`SECRETPATH` has no `.env`). Read, Grep and Edit of `.env` are blocked.
- **Barrier test (M4)** is not implemented.
- **No lease expiry or stale-agent recovery.** If an agent dies holding a claimed task, its leases stay until a human runs `task block` + `retry`. No staleness is derived from heartbeats.
- **Preview (M5)** with anoa / pen.dev is not attached. `preview` and `graph` can only be set from plan YAML, not from `task add` or MCP `task_add`.
- **`name@group` form:** the name is accepted as an opaque string; there are no group semantics (for example, sending to a group).
- **Path matching is byte-exact.** On case-insensitive or normalization-insensitive filesystems (macOS APFS), `SRC/B/y.rs` or an NFD spelling of a leased path would get a separate lease, which is a bypass. Not exploitable on Linux ext4.
- **No caller authentication.** `--agent` and `JG_AGENT` are self-asserted, so any process can act as any agent. This is by design but worth stating.
- **Not exercised live (excluded by instructions):** idle-prompt delivery through herdr, the `up` and `watch` commands, and the Pi extension inside real Pi.
- **Cosmetic:** the diff header for newly created files is `--- a/path`, not `/dev/null`.

## Test commands run

```
CARGO_TARGET_DIR=target/validator ~/.cargo/bin/cargo test --workspace            # 108 passed, 1 ignored, exit 0
CARGO_TARGET_DIR=target/validator ~/.cargo/bin/cargo clippy --workspace --all-targets -- -D warnings   # exit 0
# all below with $JG = copy of target/release/jonggrang, in fresh git repos under scratchpad/validator/p-*
jg init ; jg init (idempotence, merge with pre-existing .claude/settings.json and .mcp.json) ; jg doctor
jg task import plan.yaml (valid + 15 malformed variants) ; jg task add ... ; jg agent register ...
jg hook session_start|pre_tool|post_tool|prompt_submit|stop --agent claude  <- Claude JSON (tool_name/tool_input/cwd/session_id/transcript_path/stop_hook_active)
jg hook pre_tool|post_tool|stop --agent pi  <- {cwd,event,tool,input:{path:"@..."},output,context_used,stop_hook_active}
lease bypass matrix: ./ abs .. // /./ SRC/B case, symlink file, symlink dir, outside-root symlink, cwd=subdir, cwd=/tmp, MultiEdit, NotebookEdit, Write, Pi edit/write
Bash matrix: sed -i / echo > / cp into lease; cat .env variants; printenv/env/set/export -p; ~/.ssh, ~/.aws; eval+base64; git commit variants; git worktree add
20x parallel `jg task next` × 10 rounds ; 20 agents × 5 overlapping tasks ; 2 agents × 10 concurrent auto-extends
parallel `jg task done` (8-way once, 2-way × 15 rounds)
jg task done (gate fail → review, retry, non-assignee, unread msgs, context 0.9) ; jg diff ; git log --stat ; git status
jg link send/inbox/list ; stop hook with stop_hook_active true/false ; stray NOTES.md
jg mcp <- initialize, notifications/initialized, tools/list, tools/call task_next/task_current/link_send/task_done/lease_extend/task_add/link_list/heartbeat, unknown tool, unknown method, ping, invalid JSON
Unicode: src/ünï/**, src/日本/**, NFD variant, file named "new file [1].rs"
```

## Fixes

Applied after this validation. Each fix has a regression test that reproduces the repro above. `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` both pass.

| Defect | Fix | Regression test(s) |
|---|---|---|
| D1 | `jg-core/src/gate.rs`: `commit_paths` takes an exclusive `flock` on `.jonggrang/commit.lock` (`commit_lock`). Every index-writing git call retries for up to 10 s while `.git/index.lock` exists (`git_retry`). If the commit fails, the staged paths are unstaged (`unstage`). `finish` (`jg-core/src/lib.rs`) emits `task.commit_failed` and returns a clear error. The task stays active with its leases, so re-running `done` works (the gate runs again). | `jg-core` `d1_concurrent_finish_all_commit` (8 parallel `finish`; fails without the fix), `d1_commit_waits_for_index_lock`, `d1_failed_commit_unstages_and_can_rerun` |
| D2 | `jg-hook/src/decide.rs`: `real_target`/`real_rel` follow symlink chains, including dangling links. lease-guard checks both the given path and the real target, and change-capture records the real target. agent-first requires both paths to be under `.jonggrang/`. | `jg-hook` `d2_symlink_file_into_other_lease_blocked`, `d2_lead_symlink_out_of_jonggrang_blocked` |
| D3 | New `Ledger::add_tasks` (a default method in jg-proto, so the fakes did not change). `SqliteLedger::add_tasks` validates the whole plan, allows forward references, rejects cycles and names them, then inserts everything in one transaction. `task import` uses it. | `jg-core` `d3_add_tasks_order_independent_and_atomic`; `jg-cli` `import_plan_forward_refs_atomic_and_duplicates` |
| D4 | `#[serde(deny_unknown_fields)]` on `NewTask`, `Graph` and `Preview`. `parse_plan` errors include the task title. | `jg-core` `d4_plan_unknown_fields_rejected` |
| D5 | `jg-hook/src/security.rs`: `is_git_commit` tokenizes each segment, skips leading `VAR=value` words and git's global options (`-C <dir>`, `-c k=v`, `--git-dir[=]…`, `--work-tree`, `--no-pager`, …), and matches when the subcommand is `commit`. `-F`/`--amend` resolve relative to the `-C` directory. | `jg-hook` `security::tests::d5_git_commit_with_global_options` |
| D6 | `link send`: removed `trailing_var_arg` and `allow_hyphen_values`. `--agent` now parses anywhere; use `--` before a message that starts with `-`. | `jg-cli` `link_send_trailing_agent_flag_and_unknown_warning` |
| D7 | CLI and MCP `link_send` still store the message but warn "no such agent yet" (stderr / tool text / `unknown_agent` in `--json`). | same CLI test; `jg-mcp` `link_send_unknown_agent_warns` |
| D8 | `validate_new_task`: `agent` must be in {claude, pi}; globs must not be absolute or contain `..`; ids and dep ids must match `^[A-Za-z0-9][A-Za-z0-9_.-]*$`. | `jg-core` `d8_task_field_validation` |
| D9 | Duplicate ids within one plan are an error (`parse_plan` and `add_tasks`). Ids already on the board are still skipped, now reported as "skipped: already on the board (not updated)". | `jg-core` `d9_duplicate_id_in_plan`; CLI import test |
| D10 | CLI `task done` and MCP `task_done` check the assignee and active status before reading or acking the inbox. | `jg-cli` `done_by_non_assignee_keeps_inbox`; `jg-mcp` `task_done_by_non_assignee_keeps_inbox` |
| D11 | Context use is relative to each agent's budget: `JG_CONTEXT_WINDOW`, else the team file's `context_budget`, else the reported window, else the model id's (`[1m]`: 1M), else 200,000, stepped up (200k → 1M) once a prompt outgrows an inferred one, so it never reads above 100 % (`identity::context_tests` `rule1`…`rule5`). Current prompt size (not a sum), reset after a compaction and in a new session (`identity::context_tests`). | `jg-hook` `d11_context_budget` |
| D12 | Managed `pre_tool` heartbeats with status `working`, plus Pi's `context_used`; it does not parse the transcript. | `jg-hook` `d12_heartbeat_on_pre_tool` |
| Gap: Bash writes | New `bash-guard` (`jg-hook/src/bashwatch.rs` plus `decide.rs::bash_guard`). Bash `pre_tool` saves a `git status` snapshot and `post_tool` compares against it. Own and free paths are captured with the base taken from `HEAD`, and free paths are added to the lease. A changed path in another task's lease that the command names → post_tool block plus a `lease.violation` event. If the command does not name it → only `lease.suspect` (likely the holder's own concurrent edit). The Pi extension now sends `tool_call_id`. Limits are documented in architecture.md. | `jg-hook` `bash_write_into_other_lease_blocks_post_tool`, `bash_write_own_and_free_paths_captured` |
| Gap: `.env` via Bash | `security::check_secret_file_read` checks the file arguments of reader commands (`cat/less/head/grep/source/./base64/…`) and `< file` redirections. It uses the same predicate as `block-sensitive-files`, so a git-ignored `.env` and `.env.example` follow the Read-tool rule. | `jg-hook` `bash_reads_of_sensitive_files_blocked` |
