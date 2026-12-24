# Threat model: jonggrang
<!-- threat-model-format: 1 -->

> DRAFT written by an agent (task `threat-model-draft`). No owner has read it yet. Entries marked
> `(assumed)` are guesses; `Wanted`, `Not wanted` and `Validation` are proposals for the owners.

## System
jonggrang is one Rust binary (`crates/jg-cli`) that coordinates several coding agents (Claude Code, Pi,
Codex, opencode and other harnesses) editing one shared git checkout. It owns a SQLite task/lease ledger
(`.jonggrang/state.db`), a link bus, guardrail hooks the harnesses call on every tool use, a stdio MCP
server, and an embedded terminal runtime (`candi/`, a fork of herdr) that serves a Unix socket API.
It runs on the developer's own machine as their user, optionally attached to a remote host over SSH.
Does not ship: `crates/*/src/tests*.rs`, `candi/tests/**`, `crates/jg-cli/src/fakecandi.rs`, `examples/**`,
`scripts/**` (install tooling), `plans/**`.

Deployment facts: single user, single machine per session (assumed). No network listener; the candi API is
a Unix socket with mode 0600. Agents run as the same OS user as the human (assumed: no sandbox from
jonggrang itself; any OS sandbox comes from the harness). Hooks are on by default for every agent that
`jonggrang up` / `agent add` launches; a harness started by hand outside jonggrang gets none.

## Principals
- P1 Untrusted content: repository files, web pages, tool output, issue text, link messages from a
  compromised agent. Controls: text that agents read and may obey (prompt injection). Trusted for: nothing.
- P2 Worker / reviewer agent: an LLM harness launched by jonggrang, semi-trusted, may be prompt-injected
  by P1. Controls: tool calls (paths, Bash commands, MCP arguments), its own process env, files under its
  leases, link messages, task_done learnings and commit fields. Trusted for: editing its leased paths,
  reading the project, messaging, finishing its own task.
- P3 Lead agent: same harness trust as P2. Controls: everything P2 does plus task definitions (including
  each task's `accept` gate command), team management, pane_run, typing into any pane of its space.
  Trusted for: planning, editing `.jonggrang/` only, running shell through pane_run.
- P4 Agents and humans of another jonggrang project / session on the same machine. Controls: their own
  ledger and candi session. Trusted for: nothing in this project (assumed).
- P5 Remote SSH host (`attach --remote`, `machine`). Controls: the remote candi server, its responses,
  remote filesystem. Trusted for: hosting the user's own sessions (assumed: owned by the same user).
- P6 Human operator at the terminal. Controls: CLI, config (`jonggrang.yaml`, `~/.config/jonggrang`,
  `~/.config/candi`), keystrokes and pastes. Trusted for: everything.

## Assets
- A1 Integrity of the working tree: a task may only change files it leases; others' uncommitted work.
- A2 Integrity of git history: task commits contain only the task's files, with correct trailers.
- A3 Secrets on the machine: `.env*`, SSH keys, tokens in the environment.
- A4 Role separation: worker vs lead vs human rights (pane_run, task_add, agent management).
- A5 Integrity of project memory `.jonggrang/memory/` (committed, read by every later agent).
- A6 The user's local and remote shells: code execution as the user through candi panes or exec endpoints.
- A7 Harness integration files under `~/.config/jonggrang/harness/**` (they name the binary hooks run).

## Wanted
- W1 A worker (P2) edits, deletes or moves a file leased by another task, or commits it, without being
  blocked: path tricks, symlinks, Bash forms the hook does not parse. Where: S1, S6. Why: A1, A2. (assumed)
- W2 An agent gains lead or human rights: spoofs `JG_AGENT`/`JG_ROLE`, starts its own `jonggrang mcp` or
  `jonggrang pane` with a forged identity, reaches pane_run / pane_send on another pane, or another
  project's panes. Where: S2, S3. Why: A4, A6. (assumed) Status: env spoofing of `jonggrang mcp` fixed
  (task mcp-identity-ancestor-wins): `mcp` and `pane` share one resolver in which an agent ancestor wins
  over `JG_AGENT`/`--agent` (a disagreement is recorded as `identity.mismatch`) and the role is always the
  resolved agent's ledger row, never `JG_ROLE` (I8, I11). Still open: a process with no agent ancestor
  (e.g. started via candi outside the hooks, S5/W3) is trusted to name its agent through env.
- W3 An agent reaches the candi socket API directly (bypassing `jonggrang pane` space checks) to send
  input to the human's or another agent's pane, or to call `jonggrang.exec`. Where: S5, S1. Why: A6. (assumed)
- W4 A remote host (P5) or a crafted paste makes the local client upload or run something the user did not
  drop / ask for. Where: S4. Why: A3, A6. (assumed)
- W5 An agent reads or exfiltrates secrets past the sensitive-file / secret-command / output-redaction
  guards. Where: S1. Why: A3. (assumed)
- W6 Agent-written text (task titles, learnings, commit fields, branch names) reaches a shell, git
  argument or file path as code or as a flag. Where: S6, S7. Why: A2, A6. (assumed)
- W7 A stale MCP server (binary replaced) still commits through task_done. Where: S3. Why: A2. (assumed)

## Not wanted
(empty in this first version; owners: add the classes you close as not actionable)

## Validation
- V1 A finding names the principal (P1–P5), the exact tool call or input it sends, and the code path from
  the entry point (hook event, MCP tool, socket method) to the harmful operation. (assumed)
- V2 A guard bypass shows the hook payload JSON (or Bash command) and the decision the hook returns:
  `echo '<payload>' | JG_AGENT=… JG_ROLE=worker JG_ROOT=… jonggrang hook pre-tool --agent claude`. (assumed)
- V3 Check with `cargo test --workspace` and `cargo test --manifest-path candi/Cargo.toml`; a fix comes
  with a test next to the existing ones (`crates/jg-hook`, `crates/jg-mcp/src/tests_*.rs`,
  `candi/tests/`). (assumed)
- V4 A bypass that needs the agent to run an arbitrary program it wrote (script, compiled binary) is
  reported separately from one reachable by a plain tool call, since hooks only see the call. (assumed)

## Surfaces
### S1 Hook decisions (lease guard, security guards, bash watch)
- paths: `crates/jg-hook/src/**`, `crates/jg-cli/src/hook.rs`, `crates/jg-core/src/glob.rs`
- reached by: P2, P3 (driven by P1)
- input: harness hook payload JSON: tool name, file paths, Bash command, cwd, tool output.
- invariants:
  - I1 A non-lead edit of a path is allowed only if the path (given and symlink-resolved, relative to the
    project root) is leased by the caller's task or unleased (then auto-leased). Enforced:
    `crates/jg-hook/src/decide.rs` `lease_guard`, `real_target`, `rel_to_root`, `real_rel`.
  - I2 The lead may edit only under `.jonggrang/`, checked on both the given and the resolved path.
    Enforced: `crates/jg-hook/src/decide.rs` `pre_tool` ("agent-first").
  - I3 No managed agent edits `.jonggrang/memory/` by a tool or by a Bash write. Enforced:
    `crates/jg-hook/src/decide.rs` `pre_tool` ("memory-guard"), `crates/jg-hook/src/bashwatch.rs` `memory_write`.
  - I4 Managed agents never read `.env`/`.env.*` by any tool or Bash, and Bash commands that dump the
    environment are blocked. Enforced: `crates/jg-hook/src/security.rs` `check_sensitive_file_for`,
    `check_secret_command`, `check_secret_file_read_for`.
  - I5 A Bash command that clears or overrides `JG_*` identity before running jonggrang, runs raw
    `jonggrang runtime`/`candi` pane/agent/tab/workspace/api commands, or `git worktree add` is blocked.
    Enforced: `crates/jg-hook/src/security.rs` `check_identity_override`; `crates/jg-hook/src/decide.rs`
    `RAW_CANDI`, `WORKTREE_ADD`.
  - I6 After a Bash command, files it changed under another task's lease are reported as a LEASE
    VIOLATION. Enforced: `crates/jg-hook/src/bashwatch.rs` `save_pre`, `changes_since_pre`;
    `crates/jg-hook/src/decide.rs` `bash_guard`.
  - I7 Tool output that looks like a secret is redacted before the agent sees it. Enforced:
    `crates/jg-hook/src/security.rs` `sanitize_output`, `looks_secret`.
- sinks: file writes by the harness after an allow; shell commands; agent context (secrets).

### S2 Pane control and caller identity (`jonggrang pane`, pane_* / tab_* tools)
- paths: `crates/jg-cli/src/pane.rs`, `crates/jg-mcp/src/tools_pane.rs`
- reached by: P2, P3, P6
- input: target pane / tab / agent names, text and keys to send, commands for pane_run.
- invariants:
  - I8 The caller is taken from the nearest ancestor process of this project with `JG_AGENT` (fixed at
    exec), before the own env; an agent named in another live agent's pane is refused. Enforced:
    `crates/jg-cli/src/identity.rs` `resolve`, `crates/jg-cli/src/pane.rs` `Caller::from_env`,
    `Caller::resolve`, `ancestor_context`.
  - I9 Every target resolves inside the team's recorded workspace; panes of other workspaces or sessions are
    refused even by exact id. Enforced: `crates/jg-cli/src/pane.rs` (space resolution against `pane.list`).
  - I10 Workers and reviewers may send / key only to their own agent pane; `run` is lead only; `close`
    of the lead's pane or the board needs `--force`. Enforced: `crates/jg-cli/src/pane.rs`, `guard_close`.
- sinks: keystrokes into a shell or agent pane; pane_run shell outside the hooks.

### S3 MCP server (task, lease, link, memory, agent tools) and stale-binary guard
- paths: `crates/jg-mcp/src/**`, `crates/jg-cli/src/link.rs`, `crates/jg-core/src/lib.rs`, `crates/jg-core/src/review.rs`, `crates/jg-core/src/leasereq.rs`
- reached by: P2, P3
- input: JSON-RPC tool arguments over stdio; caller from the nearest agent ancestor process, else
  `JG_AGENT`/`--agent`; role from the agent's ledger row (`JG_ROLE` is ignored).
- invariants:
  - I11 Tool arguments never name the caller; the agent comes from the nearest agent ancestor process
    (winning over env, a mismatch recorded as `identity.mismatch`), else env; the role always from the
    agent's ledger row. Enforced: `crates/jg-cli/src/identity.rs` `resolve`, `crates/jg-cli/src/link.rs`
    `mcp_identity`, `crates/jg-mcp/src/lib.rs` `ledger_role`.
  - I12 task_add and agent-management tools are refused unless the caller's role is lead. Enforced:
    `crates/jg-mcp/src/lib.rs` `task_add`, `lead_only`.
  - I13 Once the binary at the server's exe path changes (dev/ino/mtime/len), every result carries the
    stale warning and task_done is refused unless `allow_stale`. Enforced: `crates/jg-mcp/src/stale.rs`
    `live_exe`, `Stamp`; `crates/jg-mcp/src/lib.rs` (task_done dispatch).
  - I14 task_done by a non-assignee is refused; learnings that look secret are refused. Enforced:
    `crates/jg-core/src/lib.rs` (done), `crates/jg-core/src/memory.rs` `validate_all` with `looks_secret`.
- sinks: ledger state, commits (S6), messages injected into other agents' context.

### S4 Remote attach (`attach --remote`, `machine`, dropped-file upload)
- paths: `crates/jg-cli/src/remote.rs`, `candi/src/remote/**`, `candi/src/remote.rs`
- reached by: P5, P6
- input: SSH target string, remote server responses, bracketed pastes from the local terminal.
- invariants:
  - I15 An SSH target that is empty or starts with `-` is refused (no ssh option injection). Enforced:
    `crates/jg-cli/src/remote.rs` `attach_args`.
  - I16 A paste is uploaded only when it is one complete bracketed paste naming only existing local files,
    at most 32 files of 50 MiB; remote names come from a sanitized basename into a checked private dir.
    Enforced: `candi/src/remote/drop_upload.rs` `parse_drop_payload`, `safe_basename`, `safe_remote_dir`,
    `MAX_DROP_FILES`, `MAX_DROP_FILE_BYTES`.
- sinks: ssh / scp processes; local files sent to the remote host; remote binary install.

### S5 candi server socket API and `jonggrang.exec` / `jonggrang.root`
- paths: `candi/src/api/**`, `candi/src/app/api/**`, `candi/src/server/**`, `candi/src/ipc.rs`
- reached by: any local process of the user (P2, P3, P6), the attached client (incl. over SSH from P6)
- input: NDJSON requests on the Unix socket.
- invariants:
  - I17 Server and API sockets are created owner-only (0600). Enforced: `candi/src/server/socket_paths.rs`
    `SOCKET_PERMISSION_MODE`, `candi/src/api/server.rs` `SOCKET_PERMISSION_MODE`.
  - I18 `jonggrang.exec` runs only allowlisted subcommands, operands are non-flag, bounded, without control
    characters, `root` is an existing absolute dir, and only when the server runs inside the jonggrang
    binary. Enforced: `candi/src/api/schema/jonggrang.rs` `jonggrang_exec_allowed`, `operand`, `agent_spec`;
    `candi/src/app/api/jonggrang.rs` `validate`, `jonggrang_exe`, `MAX_RUNNING_JOBS`.
  - I19 `jonggrang.root` answers at most 256 directories per request. Enforced:
    `candi/src/api/schema/jonggrang.rs` `JONGGRANG_ROOT_MAX_CWDS`.
- sinks: pane input, process spawn, `jonggrang` subprocesses on the server machine.

### S6 Gate runner and git commit of touched files
- paths: `crates/jg-core/src/gate.rs`, `crates/jg-core/src/lib.rs`
- reached by: P3 (task `accept` command), P2 (task_done, commit fields, touched files)
- input: gate command string, touched path list, commit message fields.
- invariants:
  - I20 The commit contains only the task's touched paths plus changes under the task's own leases,
    passed after `--`; commits of one project are serialized. Enforced: `crates/jg-core/src/lib.rs` (done,
    phase 3), `crates/jg-core/src/gate.rs` `commit_paths_wait`, `commit_lock`.
  - I21 The gate runs `sh -c` in the project root in its own process group with a 600 s timeout and a
    4 KiB output tail. Enforced: `crates/jg-core/src/gate.rs` `run_gate`, `GATE_TIMEOUT`, `TAIL_BYTES`.
- sinks: `sh -c` (lead-authored command), `git add` / `git commit`.

### S7 Harness integration files and branch worktrees
- paths: `crates/jg-hook/src/install.rs`, `crates/jg-hook/src/harness/**`, `crates/jg-cli/src/harnesscmd.rs`, `crates/jg-cli/src/globalsetup.rs`, `crates/jg-cli/src/clone.rs`
- reached by: P6 (and P2/P3 through `jonggrang.exec` `branch`, `team set`)
- input: binary path, harness config, team config values, branch names.
- invariants:
  - I22 Harness files are written atomically (temp file + rename) under the jonggrang config dir, never
    into the project tree or a harness's own home. Enforced: `crates/jg-hook/src/install.rs` `write`,
    `config_home`.
  - I23 A branch name must pass `git check-ref-format --branch` unchanged; derived folder names use a slug.
    Enforced: `crates/jg-cli/src/clone.rs` (check-ref-format check, `slug`).
- sinks: files that harnesses execute as hooks; `git worktree`, `git push`.

## Global invariants
- G1 Every managed agent's tool call passes the pre-tool hook before it runs; an unmanaged caller gets
  only the security guards. Enforced: `crates/jg-hook/src/decide.rs` `pre_tool`.
- G2 Commits are made by task_done only; agent-authored text goes into the message via `-m`, never a
  shell. Enforced: `crates/jg-core/src/gate.rs` `commit_paths_wait`.
