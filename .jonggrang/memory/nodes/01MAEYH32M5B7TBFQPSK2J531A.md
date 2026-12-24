---
id: 01MAEYH32M5B7TBFQPSK2J531A
kind: decision
title: '`jonggrang setup` writes the simple team shape; flags apply over the existing global file'
about:
- crates/jg-cli/src/globalsetup.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: t3
  branch: master
created: 2026-12-22T13:19:52Z
---

globalsetup::Answers round-trips through Team (from_team/to_team). Non-interactive runs start from the existing global file (or defaults) and apply flags on top, so `setup --max-agents 4 --yes` changes only that field. Output is validated with Team::parse before an atomic temp+rename write. No TTY and no --yes prints the YAML and writes nothing.
