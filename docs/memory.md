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
