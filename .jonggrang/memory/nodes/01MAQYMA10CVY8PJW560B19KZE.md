---
id: 01MAQYMA10CVY8PJW560B19KZE
kind: decision
title: Bot cleanup marks pickup records Status::Done; cleanup keeps only a `kept` issue list in State::work["cleanup"]
about:
- crates/jg-cli/src/bot/**
links: []
supersedes: []
by:
  agent: a18
  task: bot-cleanup
  branch: master
created: 2026-12-26T01:14:48Z
---

Adding a pickup Status variant is required for any new record state: pickup::load falls back to default (dropping ALL entries) when bot.json holds a status it cannot parse. Write entries back with pickup::save_entries.
