---
id: 01MAESDGQW5AKT0NQYE64MG2WH
kind: gotcha
title: Kickoff and readiness
about:
- crates/jg-cli/src/engine.rs
- crates/jg-cli/src/orchestrate.rs
- candi/src/terminal/state.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

Kickoff is stored as ledger meta kickoff:<agent> and delivered exactly once, by up or the board. Ready = status idle OR done (pi reports done, not idle) plus interactive_ready, addressed by pane id. candi keeps a managed agent's name through the claude trust dialog (Waiting phase). A nudge is recorded only after the prompt is accepted.
