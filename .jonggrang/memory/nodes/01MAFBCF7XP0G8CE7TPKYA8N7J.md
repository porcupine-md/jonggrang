---
id: 01MAFBCF7XP0G8CE7TPKYA8N7J
kind: gotcha
title: Some claude|pi strings are still literals after the harness registry
about:
- crates/jg-cli/src/main.rs
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/skill.rs
- crates/jg-hook/src/decide.rs
links: []
supersedes: []
by:
  agent: a8
  task: harness-scaffold
  branch: master
created: 2026-12-22T17:04:33Z
---

Flipping available does not update crates/jg-cli/src/main.rs clap defaults (init --agents "claude,pi", hook help "claude | pi"), team.rs error text "use claude or pi" (the check itself uses setup::KINDS; cli-scaffold-c owns team.rs), skill.rs tools_md (still names Claude and Pi), or decide.rs wait_hint which skips lease_request only when kind == "pi". render of an unknown kind still serializes HookDecision so run() can fail open.
