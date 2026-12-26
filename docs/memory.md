# Project memory

Decisions, gotchas, conventions and facts live as one markdown file per node
under `.jonggrang/memory/nodes/`. Nodes are append-only: a change is a new
node that supersedes the old one, so two branches never conflict on memory.
`jonggrang memory doctor` reports forks, dangling links and parse errors.

```bash
jonggrang memory search store --path 'todo/**'
jonggrang memory show <id-prefix>
jonggrang memory list
jonggrang memory add --kind gotcha --title "…" --body "…" --about 'todo/**'
```

Kinds: `fact`, `decision`, `convention`, `gotcha`, `module`, `retracted`.
Agents normally pass learnings when they finish a task (`task done
--learnings JSON` or `@file`, at most five). Those nodes are committed in the
same commit as the code. Claiming a task surfaces the memory that overlaps
its paths.

## Cancelled tasks

A cancelled task never commits, but what it learned is kept. `task cancel`
leaves the nodes it wrote that git does not track yet in the tree as
*pending memory*, and its output lists their ids and where they go:

- **To the replacement.** `task cancel t1 --replaced-by t1-2`, or a reason
  that names one live task (`--reason "replaced by t1-2"`). The replacement
  commits the nodes with its own code when its gate passes. It may be added
  after the cancel.
- **Otherwise, to the next task about their paths.** The first task whose
  gate passes and whose paths or leases overlap a node's `about` globs (or,
  for a node without any, the cancelled task's paths) commits it.

`jonggrang memory doctor` lists pending nodes. Lead or human only:

```bash
jonggrang memory drop <id-prefix>     # remove one pending node
jonggrang memory doctor --prune       # remove all of them, then check
```

Both refuse committed nodes and nodes of tasks that are not cancelled: those
are superseded or retracted instead.
