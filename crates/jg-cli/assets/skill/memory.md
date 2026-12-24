# jonggrang project memory

A small graph of what agents learned, kept as one markdown file per node in
`.jonggrang/memory/nodes/` and **committed with the code** of the task that
learned it. Nodes are append-only, so branches merge without conflicts.

## Reading

- `task_next` and `task_current` show "Project memory for these paths": heads
  whose `about` overlaps your leases, gotchas first.
- `mem_search {query?, path?, limit?}`: text and/or path match on current
  nodes, plus the nodes they link to. Search before editing unfamiliar code
  and before deciding something that might already have been decided.
- `mem_get {id}`: one node, its links, older versions, `superseded_by`. A
  unique id prefix works.

## Writing

- Usually: `task_done {learnings: [...]}` (at most 5). They are validated
  all-or-nothing and committed in the same commit as your code. Re-running
  `task_done` with the same learnings does not duplicate them.
- Mid-task, when another agent needs the fact now: `mem_add {kind, title, body,
  about?, links?, supersedes?}`. It belongs to your current task.
- Fields:
  - `kind`: `decision` (a choice and why), `gotcha` (a trap a later agent
    would fall into), `convention` (a rule the code follows), `fact` (an
    external truth: an API limit, data shape), `module` (what a directory is
    for), or `retracted` with `supersedes` (withdraws a node).
  - `title`: one line, at most 120 characters.
  - `body`: short, with the reason why.
  - `about`: root-relative paths/globs. The node surfaces for anyone leasing
    them.
- Revise a node with a new one that has `supersedes: ["<id>"]`. Superseding a
  node that already has a successor is refused: supersede the current one.
- Refused: secret-looking text, absolute paths or `..` in `about`, unknown
  ids.

## What makes a good learning

Good, because a later agent cannot easily see it in the code:

- `gotcha`: "Store.done() raises KeyError for unknown ids; the CLI maps it to
  exit 2". Body: why, and where it is handled.
- `decision`: "Dates are stored as UTC ISO strings, not epoch". Body: the
  reason (sorting, readability) and the alternative rejected.
- `convention`: "Every handler returns ApiError; never panic in src/api".

Bad:

- A diary entry ("Implemented t3", "Added tests", "Fixed the bug"): the commit
  says that.
- Restating the task goal or code that is obvious from reading it.
- Anything personal, temporary ("I'm waiting on t2") or secret.

Never edit `.jonggrang/memory/` files directly: the memory-guard hook blocks it.
