---
id: 01MB4Q6FT0HC70VKMGX26KWGN5
kind: gotcha
title: 'agentcmd.rs submodules need #[path = "agentcmd/x.rs"]'
about:
- crates/jg-cli/src/agentcmd.rs
links: []
supersedes: []
by:
  agent: a73
  task: agent-auto-resume
  branch: master
created: 2026-12-31T00:15:02Z
---

agentcmd.rs declares its submodules with explicit #[path] attributes. Inserting a `mod` line between an existing #[path] and its mod steals that path (my resume mod silently became revive.rs). Give each new mod its own #[path].
