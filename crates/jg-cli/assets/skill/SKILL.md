# jonggrang: how to work in this team

You are one of several coding agents editing **one shared checkout at the same
time**. There are no worktrees and no per-agent branches. Jonggrang keeps you
apart, and its hooks enforce the rules on every tool call. Treat a hook's block
message as an instruction. Do not look for a way around it.

- **Task**: your unit of work, with a goal, leased `paths`, `deps` and a gate
  (`accept`). You have at most one current task.
- **Lease**: ownership. You may edit only files your task leases. Editing a
  file that no task leases adds it to your lease. Editing a file another task
  leases is blocked.
- **Gate**: `task_done` runs the task's `accept` command from the project root.
  Pass: jonggrang commits exactly the files your task touched (`tN: <title>`,
  `Jonggrang-Task`/`Jonggrang-Agent`/`Co-authored-by` trailers, plus `Cargo.lock`
  when a touched `Cargo.toml` changed it); the task is `done`, or waits in
  `approval` until a reviewer approves it. Fail: `review`, leases released.
- **Link bus**: durable messages between agents. Unread messages block both `task_done` and stopping.
- **Memory**: what earlier tasks learned, committed with the code in
  `.jonggrang/memory/`.

Identity comes from env: `JG_AGENT` (your stable agent id, e.g. `a2`),
`JG_ROLE` (`lead`, `worker` or `reviewer`), `JG_KIND` (`claude` or `pi`) and
`JG_ROOT` (the project root). Your display name (e.g. `worker-1`) is separate
and can change: the lead or the human may rename any agent.

## Tools

Claude Code calls the MCP tools as `mcp__jonggrang__<name>`. Pi has the `jg_`-prefixed
tools. Both are tool calls, not shell commands. Where Pi has no tool, run the
`jonggrang …` CLI through bash. Full parameters: `jonggrang skill tools`.

| Purpose | Claude (MCP) | Pi |
|---|---|---|
| claim the next task / show mine | `task_next`, `task_current` | `jg_task_next`, `jg_task_current` |
| finish: gate, commit, learnings | `task_done` | `jg_task_done` |
| give up, or wait for another task or path | `task_block`, `task_wait` | `jg_task_block`, `jg_task_wait` |
| split my task / hand it off / checkpoint note | `task_split`, `task_handoff`, `task_note` | none yet: `jg_link_send` the lead |
| message an agent / read my messages | `link_send`, `link_inbox` | `jg_link_send`, `jg_link_inbox` |
| list agents, roles, tasks | `link_list` | `jg_link_list` |
| ask for a leased file / release mine | `lease_request`, `lease_requests`, `lease_release` | `jg_lease_request`, `jg_lease_requests`, `jg_lease_release` |
| show one task / the board | `task_get`, `task_list` | `jonggrang task get tN`, `jonggrang task list` |
| show who leases what | `lease_list` | `jg_lease_list` |
| add a glob to my lease | `lease_extend` | `jg_lease_extend` (or edit the file: auto-extends) |
| review (role `reviewer`) | `review_next`, `review_approve`, `review_reject` | `jg_review_next`, `jg_review_approve`, `jg_review_reject`; `jg_diff` shows the change |
| search / read / record memory | `mem_search`, `mem_get`, `mem_add` | `jg_mem_search`, `jg_mem_get`, `jg_mem_add` |
| report context use | `heartbeat` | automatic |
| add / cancel a task (lead only) | `task_add`, `task_cancel` | `jonggrang task add …`, `jg_task_cancel` |
| manage the team (lead only) | `agent_add`, `agent_stop`, `agent_restart`, `agent_forget`, `agent_hide`, `agent_show`, `agent_place`, `agent_rename` | `jg_agent_add`, `jg_agent_stop`, `jg_agent_place`, `jg_agent_rename`, else `jonggrang agent …` |
| candi in my own space only: read any pane; type only into my own agent pane (`jonggrang skill lead`) | `pane_list`, `pane_read`, `pane_wait_output`, `pane_send`, `pane_keys`; lead only: `pane_run`, `agent_prompt`, `pane_split`, `pane_close`, `pane_move`, `pane_focus`, `tab_create`, `tab_close`, `tab_rename` | `jg_pane_list`, `jg_pane_read`, `jg_pane_wait_output`, `jg_pane_send`, `jg_pane_keys`, `jg_pane_run`, `jg_agent_prompt`, `jg_pane_split`, `jg_pane_close`, `jg_pane_move`, `jg_pane_focus`, `jg_tab_create`, `jg_tab_close`, `jg_tab_rename` |

## Work loop (worker)

1. Call `task_next`: the task, your leased paths, the gate and "Project memory
   for these paths". Read all of it. No task ready: end your turn (the board
   nudges you when one is).
2. Before you touch unfamiliar code, call `mem_search` with `path` (and/or `query`).
3. Edit only inside your leases. Use Edit/Write for project files; `lease_extend` any file
   you change through Bash or a generator, or `task_done` refuses (it would miss the commit).
4. Meet the project's standing rules (AGENTS.md: docs, an API for every feature …), then run the gate yourself from the project root until it passes.
5. If messages arrived, call `link_inbox` and act on them.
6. Call `task_done` with a `commit` object `{context, what, why, tradeoff,
   caveats}` (the repo's commit convention: it becomes the `Context:` …
   `Caveats:` lines of the task commit) and learnings if any (see Memory). Gate
   passed: end your turn; the board prompts you with the next task (fresh session).

You may stop only with no claimed or running task: `task_done`, `task_wait`, `task_handoff` or `task_block`.

**Reviewers** (role `reviewer`): the board prompts you when a task in `approval` needs your lane (your focus: `code`, or e.g. `security`, `e2e`).
`review_next` claims it, names the lane and says how to see the change (`jonggrang diff tN`); check
it against the goal, then `review_approve {task}` (`done` once every lane it needs is approved) or
`review_reject {task, reason}` (back to its previous assignee with your reason; all lanes reset).

## Situation → action

| Situation | Do this |
|---|---|
| `LEASE GUARD: '<path>' is leased by task tN (held by A)` | Don't touch the file. If you can do without it, stay inside your own paths. Else `lease_request {path, reason}` asks A to release it (you get a message when it is free; meanwhile keep working or `task_wait {path}`). If you need tN's finished work, `task_wait {on: "tN", reason}` and end your turn. |
| `lease_request #N: … asks you to release …` (you hold the lease) | No longer need that glob: `lease_release {glob}` (the asker is told). Already touched a file there, such as a shared `main.rs`, and done with it: `lease_release {glob, commit: true}` commits your change to it now as a partial commit, then releases it. Still need it: `link_send` why not and when you will be done. `lease_requests` lists the open ones. |
| `LEASE GUARD: you have no current task` | Call `task_next` first. |
| `LEASE VIOLATION` after a Bash command | Undo exactly what your command changed in those files by hand. Never use `git checkout` or `git restore`: the holder may have uncommitted work there. Then handle it as LEASE GUARD. |
| A local check (fmt, clippy, tests) fails only in files you don't lease | Not yours: a failed gate re-runs in an isolated copy (HEAD + your leased files), so other tasks' WIP never fails it. Call `task_done`; don't `task_wait` for it. To check first: `jonggrang skill hooks` (Gate runs isolated). |
| You need another task's output (API, type, file) | Call `task_wait {on: "tN", reason}` (or `{path, reason}`), then end your turn. You keep your task and leases. `not waiting: … already done` or `free now`: continue. Refused (cycle, blocked or review target): work around it, `link_send` the lead, or `task_block`. |
| Prompt `▶ resume tN: …` | The wait is over. Re-read the files the other task touched (listed in the prompt) and the memory shown, then continue. Bad news (blocked, reclaimed, deadlock): work around it, ask the lead, wait again later, or `task_block`. |
| The task is more than one assignee can finish | `task_split {keep_paths, parts}` keeps what you finish and queues the rest as new tasks (their paths must not overlap the ones you keep; every open task that depended on yours now also waits for them). Cannot finish at all: `task_handoff {note, to?}` puts it back with your note for the next assignee (no `note`: your latest `task_note` is reused); its leases are released at once (your uncommitted files stay parked for the task), then end your turn: the board restarts you fresh. `[jonggrang] checkpoint: …` (context filling up): call `task_note {text}` (done, files touched, what is left, how to verify), then keep working; the next holder sees it in `task_next`/`task_get`. |
| Inside `task_done`: gate failed / gate passed | Failed: the task is in `review`, its leases are released and it is not yours. Stop editing its files; `link_send lead` the failing check and the fix it needs (the lead can `jonggrang task retry tN`); then `task_next`. Passed while a reviewer is on the team: it waits in `approval` (commit made, leases released) until approved or sent back to you with a reason, queued for you first. |
| `[Link: N message(s) received]` | Read every `From "name":` block, do what it asks, and reply only if a reply is needed. |
| `task_done` refused: unread messages | The refusal shows them (now marked read). Act on them, then call `task_done` again. |
| `STOP GATE: task tN … is not finished` | Call `task_done`, `task_wait`, `task_handoff` or `task_block`. |
| `OUTPUT GATE: new untracked .md file(s)` | Move your notes under `.jonggrang/` (or `docs/` if they are real documentation), or delete them. |
| `task_next` says no task is ready | End your turn. |
| Tool result starts `⚠ jonggrang was reinstalled after this agent started` | Your MCP server runs the old binary (the lead was told). `task_done` still runs, with a warning, when the installed binary is a newer release, or the same release built from the same or a later commit; it is refused when it is older, from another branch, or unknown. Then wait for the lead to restart you; `allow_stale: true` forces it only if the lead says so. |
| Stuck, or work outside your task's scope | Stuck (missing info, broken dependency): `task_block {reason}` with what you need. Outside scope: don't do it; `link_send lead` a proposal (only the lead adds tasks). |

## Messages

- Address agents by name or id (`link_list`), e.g. `worker-2` or `a3`; `*` = all.
  A renamed agent still gets mail at its old name; use the new one.
- `jonggrang` broadcasts team changes (`… joined as worker (pi)`, `… left;
  its task tN is back in the queue`, `<old> is now <new>`): follow renames.
  A hidden agent's pane is only parked: it is live and gets messages.
- One message per ask or fact, self-contained: path, symbol, what you need,
  what you will do meanwhile. Example: "t3 needs `get(id)` in todo/store.py
  (your t1). I'm waiting on t1 (task_wait); ping me if you won't add it."
- Don't send chit-chat, acknowledgement-only replies or pasted code. Point to
  paths instead.

## Memory

- Pass `task_done` up to 5 `learnings`: things a later agent must know and
  cannot see in the code: `{kind, title, body, about}` with `kind` one of
  `decision`, `gotcha`, `convention`, `fact`, `module`; `about` globs make it
  surface for those paths.
- Good: `{kind: "gotcha", title: "Store writes the JSON file on every call; tests must use a temp TODO_FILE", body: "Otherwise tests clobber ./todo.json …", about: ["todo/store.py", "tests/**"]}`
- Bad: "Implemented POST /todos" (the commit says that), "Fixed tests",
  restating the goal, or any secret (refused).
- To change a node, add a new one with `supersedes: [id]`. Never edit
  `.jonggrang/memory/` directly (MEMORY GUARD). `mem_add` mid-task only when
  others need the fact now. More: `jonggrang skill memory`.

## Never

- Edit, move or delete files leased by another task, with any tool (Bash
  `sed -i`, `mv`, `rm`, `>` included), even for a "one-line fix".
- Run `git commit`, `git add -A`, `git commit -a`, `git stash`, `git reset`,
  `git checkout -- …`, `git restore`, `git clean`, `git rebase`, switch
  branches, or run `git worktree add` (blocked): the checkout is shared, so
  these sweep up or destroy other agents' uncommitted work. `task_done`
  commits for you. Hooks block only `git worktree add`; the rest is on you.
- Read `.env` or `.env.*` in any way (managed agents are always denied), dump
  the environment (`env`, `printenv`, `set`, `export`) or echo secrets. Read
  `.env.example` for variable names instead.
- Dodge a hook with renames, symlinks (they are resolved), scripts that write
  for you, or another tool.
- Edit jonggrang's state under `.jonggrang/`, or leave stray `.md` reports.
- Start a second task while you have one, or add tasks as a worker.

## Lead (`JG_ROLE=lead`)

Plan and delegate; you may edit only `.jonggrang/` files. Add tasks with
`task_add {id, title, goal, paths, deps, accept, agent?, profile?, role?}`. Pi leads use
`jonggrang task add --id … --title … --paths a,b --deps … --accept "…"`, or
write `.jonggrang/plan.yaml` and run `jonggrang task import .jonggrang/plan.yaml`.
Give every task a short kebab-case `id` (`hidden-show`, not the default `t<N>`),
disjoint `paths`, a real gate in `accept`, and `deps` for order.
React to `[jonggrang] board update` messages. Size the team with `agent_add` /
`agent_stop`, or let the board do it: an `autoscale:` block in `jonggrang.yaml`
adds workers (its `harnesses` in turn, never past `max_agents`) while ready
tasks outnumber idle workers and stops idle ones (never below `min_workers`);
you get one `[jonggrang] autoscale:` line per change. A dead pane:
`agent_restart {agent}` respawns it with the same id, name and task;
`agent_forget {agent}` or `{all: true}` drops gone agents (names become free);
`agent_hide` / `agent_show` park or restore a pane without stopping the agent. Details: `jonggrang skill lead`.

## Inspect state (CLI, read-only)

`jonggrang status --json`, `jonggrang task list`, `jonggrang task get tN`, `jonggrang diff tN`,
`jonggrang lease list`, `jonggrang link list`, `jonggrang memory search <words> --path <glob>`,
`jonggrang events --since N`, `jonggrang report` (session report). More: `jonggrang skill cli`; block messages: `jonggrang skill hooks`.
