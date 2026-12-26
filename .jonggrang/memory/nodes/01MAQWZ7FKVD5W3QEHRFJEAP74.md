---
id: 01MAQWZ7FKVD5W3QEHRFJEAP74
kind: convention
title: Bot behaviours plug in as bot/<name>.rs implementing handler::Handler, replacing its Stub in handler::registry
about:
- crates/jg-cli/src/bot.rs
- crates/jg-cli/src/bot/**
links: []
supersedes: []
by:
  agent: a15
  task: bot-core
  branch: master
created: 2026-12-26T00:45:48Z
---

The poll loop (bot::poll_once) checks trust (can_write, not the bot itself) and the bot.<switch> config before calling Handler::handle, so handlers must not re-check them. Keep per-handler data under State::work[<handler name>]; the state is saved after every event and tick. When a handler starts using Ctx fields, Lane::id/parse or Forge::create_pr/review_comment/checkout_pr, remove the #[allow(dead_code)] on them.
