---
id: 01MAEYE6TYD8HGDB7BPXQFT9Q3
kind: decision
title: jonggrang setup writes the simple team shape; flags apply over the existing global file
about:
- crates/jg-cli/src/globalsetup.rs
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: t3
  branch: master
created: 2026-12-22T13:18:18Z
---

globalsetup.rs: Answers {lead, max_agents, layout, board, files, git, workers} <-> Team (one agents tab `team`, optional files/git tabs, lead + worker-N). Non-interactive: answers come from the existing global file (else defaults) and flags override only what they name; --yes writes, --print or no-TTY-without---yes prints only. Custom shapes (several agents tabs, reviewers) are flattened if rewritten by setup. Validated with Team::parse, written via temp file + rename. Runs before project lookup in main.rs dispatch (needs no project).
