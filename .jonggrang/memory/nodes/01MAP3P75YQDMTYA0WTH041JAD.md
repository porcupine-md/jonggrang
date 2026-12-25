---
id: 01MAP3P75YQDMTYA0WTH041JAD
kind: gotcha
title: 'Hook blocks `jonggrang … --agent <other>`: a new command whose --agent means a kind must be exempted'
about:
- crates/jg-hook/src/security.rs
- crates/jg-hook/src/decide.rs
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: a6
  task: cli-lead-only
  branch: master
created: 2026-12-25T08:04:44Z
---

crates/jg-hook/src/security.rs jonggrang_agent_flags skips `task add` and `hook`, where --agent is an agent kind (claude|pi). decide.rs compares every other --agent value with the caller by canon_agent. A new subcommand that uses --agent for a kind or a target must be added to that skip list, or managed agents are blocked from it.
