---
id: 01MAQXTVG8T94W4E419HAW90H8
kind: gotcha
title: 'bot/tests.rs dispatch test must not use handler::registry(): real pickup/review start teams'
about:
- crates/jg-cli/src/bot/tests.rs
- crates/jg-cli/src/bot/handler.rs
links: []
supersedes: []
by:
  agent: a17
  task: bot-relay
  branch: master
created: 2026-12-26T01:00:54Z
---

Pickup::real() and review would run real `jonggrang branch`/candi in a unit test. The dispatch test builds its own list (Stub pickup, Stub review, Relay::new() which fails safely without .jonggrang/state.db). Keep handler::Stub public for it.
