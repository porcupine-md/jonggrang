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

A cancelled task never commits. `task cancel` removes the nodes it wrote that
git does not track yet, and lists their ids. Committed nodes stay.

`jonggrang memory doctor --prune` removes such nodes of tasks cancelled
earlier, then runs the usual checks. Any agent may run it. It never touches
committed nodes or nodes of tasks that are not cancelled.
