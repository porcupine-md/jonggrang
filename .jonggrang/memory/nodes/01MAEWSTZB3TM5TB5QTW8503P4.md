---
id: 01MAEWSTZB3TM5TB5QTW8503P4
kind: convention
title: Test jg-cli internals by unit tests; integration tests go through the binary (`up --dry-run --json`)
about:
- crates/jg-cli/tests/team.rs
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/fakecandi.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: team-file
  branch: master
created: 2026-12-22T12:49:42Z
---

jg-cli is binary-only, so tests/*.rs can't import team.rs. `jonggrang up --dry-run [--json]` prints the resolved team (file + flags + --no-files) without candi; tests/team.rs uses it. Candi-facing code (build_agent_tabs, apply_tab_layout) is unit-tested in orchestrate.rs with fakecandi (fake_layout_candi hands out pane/tab ids).
