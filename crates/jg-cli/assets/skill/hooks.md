# jonggrang hooks: every policy and its message

Every Claude/Pi tool call goes through `jonggrang hook <event>`. Policies run in
order and the first block wins. The messages below start with the exact text
you will see, so you can recognise them.

## Before a tool runs (pre_tool)

| Policy | Applies to | Message starts with | What to do |
|---|---|---|---|
| block-sensitive-files | Read/Edit/Write/Grep/Glob on `.env`, `.env.*`, keys (`.pem`, `.key`, `id_rsa`, `credentials`, `.ssh/`, …) | `DENIED: '<path>' is blocked — env files hold secrets` / `DENIED: Access to '<path>' is blocked — sensitive file` | Don't retry. Read `.env.example`, `.env.sample` or `.env.template` for names, or ask the human. |
| block-secret-commands | Bash: `env`, `printenv`, bare `set`/`export`, `export X=literal`, `aws configure list`, `gh auth token`, `kubectl config view` (without `--minify`), `echo $…TOKEN`, readers (`cat`, `grep`, `source`, `<`, …) of sensitive files or `.env*` globs | `DENIED: '<segment>' …` | Don't retry another way. Do the job without the secret. |
| commit-convention | Bash `git commit` whose message has a `Co-authored-by:` trailer | `COMMIT CONVENTION: agent commit is missing required structured field(s)` | You should not be committing (task_done commits). If a human asked you to, include `Context:`, `What:`, `Why:`, `Tradeoff:`, `Caveats:` lines. |
| no-worktree | Bash `git worktree add` | ``BLOCKED: `git worktree add` is not used here`` | Edit in this checkout; leases protect your files. |
| candi-scope | Bash `jonggrang runtime …` / `jonggrang candi …` / `candi …` with `pane`, `agent`, `tab`, `workspace` or `api` (all roles) | `CANDI SCOPE: raw \`jonggrang runtime\` / \`candi\` … are not for agents` | Use the pane tools (`pane_list`, `pane_read`, `pane_send`, …) or `jonggrang pane …`: they stay inside your team's space. |
| security-review | a reviewer holding the `security` lane of a task (claimed, not yet approved): every Edit/Write except its reply files `.jonggrang/reviews/tN/review-output.txt` / `review-verdicts.txt`; every Bash command except `jonggrang security packet\|gate …`, `jonggrang diff …` and read-only `cat`/`rg`/`grep`/`ls`/`head`/`tail`/`wc`/`git show\|log\|diff` (alone or piped; no redirects, lists or substitutions; no git `-c`/`--config-env`/`-C`/`--git-dir`/`--work-tree`/`--output`/`--ext-diff`/`--textconv`) | `SECURITY REVIEW: you hold the security review of tN, which is read-only` | Read and search with your tools, write the JSON reply to the file named, run `jonggrang security gate tN`. |
| memory-guard | Edit/Write under `.jonggrang/memory/` (all roles) | `MEMORY GUARD: '<path>' is project memory` | Use `task_done` learnings or `mem_add`; to revise a node, `supersedes` it. |
| agent-first | the lead editing anything outside `.jonggrang/` | `AGENT-FIRST: the lead may not edit '<path>'` | Add a task for a worker. |
| lease-guard | Edit/Write by a worker or reviewer | `LEASE GUARD: you have no current task, so you may not edit` | Call `task_next` first. |
| lease-guard | same | `LEASE GUARD: '<path>' is leased by task tN (held by A). Do not edit it.` | `link_send` A, stay in your paths, or call `task_wait {on: "tN"}` and stop. |
| lease-guard | same | `LEASE GUARD: could not extend task tN's lease to '<path>'` | Someone else leases an overlapping glob: coordinate via `link_send`. |
| change-capture | your allowed edits | (silent) | Records the file's base for `jonggrang diff tN` and the commit, and marks your task `running`. |

## After a tool ran (post_tool)

| Policy | Message starts with | What to do |
|---|---|---|
| bash-guard | `LEASE VIOLATION: your Bash command modified file(s) leased by other tasks:` | Undo exactly your change by hand. Never `git checkout`/`git restore` (the holder may have uncommitted work). Then `link_send` the holder or call `task_wait`. |
| bash-guard | `[jonggrang] Your Bash command changed … without a current task` | Claim a task before changing project files. |
| sanitize-output | `⚠ SECRET LEAK DETECTED in tool output` | Never repeat, write or commit the value. Tell the human. |
| inbox-inject | `[Link: N message(s) received]` then `From "name":` blocks | Act on the messages. They are already marked read. |

How bash-guard works: it diffs `git status` before and after each Bash command.
Changed paths in your lease, or free paths the command names, become part of
your task. A free path the command does not name (a side effect) is ignored and
will not be committed. Git-ignored files are invisible to it.

## When you try to stop (stop)

| Message starts with | Meaning |
|---|---|
| `You have unread messages. Read them and act on them before stopping.` | Act on the batch shown, then stop. |
| `STOP GATE: task tN ("…") is not finished` | Call `task_done`, `task_wait` (a waiting task may stop) or `task_block`. |
| `OUTPUT GATE: new untracked .md file(s) outside approved locations:` | Move the notes under `.jonggrang/` or `docs/`, or delete them. These stay allowed: `README*`, `AGENTS.md`, `CLAUDE.md`, `SKILL.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, anything under a `docs/` directory, `.claude/` or `.pi/`, and files your task's `paths` plan. |

## Session start

It registers you, then prints `[jonggrang] You are agent "<name>" with role …`
with your current task, its leases, gate and memory, plus any unread messages.

## Gate runs isolated

When the gate fails in the shared tree, `task_done` runs it again in an
isolated copy: HEAD plus only your task's leased files. Other tasks'
uncommitted work cannot fail it. A local `cargo fmt`, clippy or test run that
fails only in files you don't lease is not your failure: call `task_done`, do
not `task_wait` on that task. To check first, build the same copy in your
scratch dir: `git archive HEAD | tar -x -C <scratch>/tree`, copy your leased
files in, and run the gate there with `CARGO_TARGET_DIR=<root>/target` (reuses
the build cache; never delete `target/`).

## Refusals from the task tools (not hooks)

- `task_done refused: you had unread messages (now marked read)`: act on them,
  then call `task_done` again.
- `gate failed: task tN is now review and its leases were released.` The gate
  output tail follows. The task is no longer yours: report it to the lead.
- `task_done refused: task tN: N file(s) changed since it was claimed lie
  outside every lease …`: files changed after your claim (through Bash, a
  code generator such as a schema/snapshot update, `sed`) that no lease
  covers would be left out of the commit while the gate passes on the shared
  tree. `lease_extend` each one that belongs to your task, revert the ones
  that do not, then call `task_done` again. Only when someone else (another
  agent, the human) changed them: `task_done {allow_stray: "<reason>"}`
  (CLI `--allow-stray <reason>`); the reason goes to the event log.
- `task tN: gate passed but the commit failed; … Run task done again.` The
  task keeps its leases. Run `task_done` again.
- `task_add refused: only the lead may add tasks`: `link_send` the lead a
  proposal instead.
