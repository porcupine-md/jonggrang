---
id: 01MAQXW6MX3WM3ETQ2MBAXYZEZ
kind: gotcha
title: forge::bot_tests::github_writes can fail once in a full parallel `cargo test -p jg-cli` and pass on rerun
about:
- crates/jg-cli/src/forge/**
links: []
supersedes: []
by:
  agent: a18
  task: bot-pickup
  branch: master
created: 2026-12-26T01:01:38Z
---

Seen during the bot-pickup gate (panic at create_pr unwrap, bot_tests.rs:102) while it passed alone and in two later full runs. Probably the fake gh binary racing; rerun before chasing it.
