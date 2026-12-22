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
  when a touched `Cargo.toml` changed it); the task is `done`, or `approval`
  while a reviewer is on the team (`review_next`, `review_approve`,
  `review_reject`). Fail: the task goes to `review`, its leases are released.
- **Link bus**: durable messages between agents. Unread messages block both
  `task_done` and stopping.
- **Memory**: what earlier tasks learned, committed with the code in
  `.jonggrang/memory/`.

Identity comes from env: `JG_AGENT` (your stable agent id, e.g. `a2`),
`JG_ROLE` (`lead`, `worker` or `reviewer`), `JG_KIND` (`claude` or `pi`) and
`JG_ROOT` (the project root). Your display name (e.g. `worker-1`) is separate
and can change: the lead or the human may rename any agent.

## Tools

Claude Code calls the MCP tools as `mcp__jonggrang__<name>`. Pi has the
`jg_`-prefixed tools. Both are tool calls, not shell commands. Where Pi has
no tool, run the `jonggrang …` CLI through bash.

| Purpose | Claude (MCP) | Pi |
|---|---|---|
| claim the next task | `task_next` | `jg_task_next` |
| show my current task | `task_current` | `jg_task_current` |
| finish: gate, commit, learnings | `task_done` | `jg_task_done` |
| give up, with a reason | `task_block` | `jg_task_block` |
| wait for another task or path | `task_wait` | `jg_task_wait` |
| message an agent | `link_send` | `jg_link_send` |
| read my messages | `link_inbox` | `jg_link_inbox` |
| list agents, roles, tasks | `link_list` | `jg_link_list` |
| search project memory | `mem_search` | `jg_mem_search` |
| read one memory node | `mem_get` | `jg_mem_get` |
| record a learning now | `mem_add` | `jg_mem_add` |
| show one task | `task_get` | `jonggrang task get tN` |
| show the board | `task_list` | `jonggrang task list` |
| show who leases what | `lease_list` | `jonggrang lease list` |
| add a glob to my lease | `lease_extend` | edit the file (auto-extends) |
| add a task (lead only) | `task_add` | `jonggrang task add …` |
| manage agents (lead) | `agent_add`, `agent_stop`, `agent_rename`, `agent_restart`, `agent_forget`, `agent_hide`, `agent_show` | `jg_agent_add`, `jg_agent_stop`, `jg_agent_rename`, else `jonggrang agent …` |
| ask for / give up a leased file | `lease_request`, `lease_requests`, `lease_release` | none yet |
| split or hand off your task | `task_split`, `task_handoff` | none yet |
| report context use | `heartbeat` | automatic |

For full parameters, run `jonggrang skill tools`.

## Work loop (worker)

1. Call `task_next`. It returns the task, your leased paths, the gate and
   "Project memory for these paths". Read all of it. If no task is ready, end
   your turn: the board nudges you when one becomes ready.
2. Before you touch unfamiliar code, call `mem_search` with `path` (and/or
   `query`).
3. Edit only inside your leases. Use the Edit/Write tools for project files: a
   Bash change is attributed to your task only when the command names the path.
4. Run the gate command yourself, from the project root, until it passes.
5. If messages arrived, call `link_inbox` and act on them.
6. Call `task_done` with a `commit` object `{context, what, why, tradeoff,
   caveats}` (the repo's commit convention: it becomes the `Context:` …
   `Caveats:` lines of your task's commit) and learnings if there are any (see
   Memory). Then call `task_next` again.

You may stop only when you have no claimed or running task. To get there,
finish it (`task_done`), wait (`task_wait`) or block it (`task_block`).

## Situation → action

| Situation | Do this |
|---|---|
| `LEASE GUARD: '<path>' is leased by task tN (held by A)` | Don't touch the file. If you can do without it, stay inside your own paths. If A must change it, `link_send` A one concrete request. If you need tN's finished work, call `task_wait {on: "tN", reason}` and end your turn. |
| `LEASE GUARD: you have no current task` | Call `task_next` first. |
| `LEASE VIOLATION` after a Bash command | Undo exactly what your command changed in those files by hand. Never use `git checkout` or `git restore`: the holder may have uncommitted work there. Then handle it as LEASE GUARD. |
| You need another task's output (API, type, file) | Call `task_wait {on: "tN", reason}` (or `{path, reason}`), then end your turn. You keep your task and leases. |
| `task_wait` answers `not waiting: … already done` or `free now` | Continue working. |
| `task_wait` is refused (cycle, blocked or review target) | Don't wait. Work around it, `link_send` the lead, or call `task_block`. |
| Prompt `▶ resume tN: …` | The wait is over. Re-read the files the other task touched (listed in the prompt) and the memory shown, then continue your task. |
| `▶ resume` with bad news (blocked, reclaimed, deadlock) | Decide: work around it, ask the lead, wait again later, or `task_block`. |
| `[Link: N message(s) received]` | Read every `From "name":` block, do what it asks, and reply only if a reply is needed. |
| `task_done` refused: unread messages | The refusal shows them (now marked read). Act on them, then call `task_done` again. |
| Gate failed inside `task_done` | The task is in `review`, its leases are released and it is not yours. Stop editing its files. `link_send lead` the failing check and the fix it needs (the lead can `jonggrang task retry tN`). Then call `task_next`. |
| `STOP GATE: task tN … is not finished` | Call `task_done`, `task_wait` or `task_block`. |
| `OUTPUT GATE: new untracked .md file(s)` | Move your notes under `.jonggrang/` (or `docs/` if they are real documentation), or delete them. |
| `task_next` says no task is ready | End your turn. |
| Stuck: missing info, broken dependency, impossible goal | Call `task_block {reason}` with what you need to continue. |
| Work outside your task's scope | Don't do it. `link_send lead` a proposal (only the lead adds tasks). |

## Messages

- Address agents by name or id (`link_list`), e.g. `worker-2` or `a3`. A
  renamed agent still gets mail at its old name; use the new one. `*` = all.
- `jonggrang` broadcasts team changes (`… joined as worker (pi)`, `… left;
  its task tN is back in the queue`, `<old> is now <new>`): follow renames.
  A hidden agent's pane is only parked: it is live and gets messages.
- Send one message per ask or fact, self-contained: path, symbol, what you
  need, and what you will do meanwhile. Example: "t3 needs `get(id)` in
  todo/store.py (your t1). I'm waiting on t1 (task_wait); ping me if you won't
  add it."
- Don't send chit-chat, acknowledgement-only replies or pasted code. Point to
  paths instead.

## Memory

- Pass `task_done` up to 5 `learnings`: things a later agent must know and
  cannot see in the code. Each is `{kind, title, body, about}`, where `kind` is
  `decision`, `gotcha`, `convention`, `fact` or `module`. Use `about` globs so
  the learning surfaces for those paths.
- Good: `{kind: "gotcha", title: "Store writes the JSON file on every call; tests must use a temp TODO_FILE", body: "Otherwise tests clobber ./todo.json …", about: ["todo/store.py", "tests/**"]}`
- Bad: "Implemented POST /todos" (the commit says that), "Fixed tests",
  restating the goal, or any secret (refused).
- To change a node, add a new one with `supersedes: [id]`. Never edit
  `.jonggrang/memory/` directly (MEMORY GUARD). Use `mem_add` mid-task only
  when others need the fact now.
- For more, run `jonggrang skill memory`.

## Never

- Edit, move or delete files leased by another task, with any tool (Bash
  `sed -i`, `mv`, `rm`, `>` included), even for a "one-line fix".
- Run `git commit`, `git add -A`, `git commit -a`, `git stash`, `git reset`,
  `git checkout -- …`, `git restore`, `git clean`, `git rebase`, switch
  branches, or run `git worktree add` (blocked). The checkout is shared, so
  these sweep up or destroy other agents' uncommitted work. `task_done` commits
  for you. Hooks block only `git worktree add`, so the rest is on you.
- Read `.env` or `.env.*` in any way (managed agents are always denied), dump
  the environment (`env`, `printenv`, `set`, `export`) or echo secrets. Read
  `.env.example` for variable names instead.
- Dodge a hook with renames, symlinks (they are resolved), scripts that write
  for you, or another tool.
- Edit jonggrang's state under `.jonggrang/`, or leave stray `.md` reports.
- Start a second task while you have one, or add tasks as a worker.

## Lead (`JG_ROLE=lead`)

Plan and delegate; you may edit only `.jonggrang/` files. Add tasks with
`task_add {title, goal, paths, deps, accept, agent?, role?}`. Pi leads use
`jonggrang task add --title … --paths a,b --deps t1 --accept "…"`, or write
`.jonggrang/plan.yaml` and run `jonggrang task import .jonggrang/plan.yaml`.
Give tasks disjoint `paths`, a real gate in `accept`, and `deps` for order.
React to `[jonggrang] board update` messages. Details: `jonggrang skill lead`.

## Inspect state (CLI, read-only)

`jonggrang status --json`, `jonggrang task list`, `jonggrang task get tN`,
`jonggrang diff tN`, `jonggrang lease list`, `jonggrang link list`,
`jonggrang memory search <words> --path <glob>`, `jonggrang events --since N`.
For more, run `jonggrang skill cli`; for every block message, run
`jonggrang skill hooks`.
