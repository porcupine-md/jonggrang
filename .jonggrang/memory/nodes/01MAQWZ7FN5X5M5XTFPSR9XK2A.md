---
id: 01MAQWZ7FN5X5M5XTFPSR9XK2A
kind: fact
title: 'Fake gh for forge tests: fixtures/gh.sh maps `gh api PATH` to api/<PATH with /?&=:{} as _>.json'
about:
- crates/jg-cli/src/forge/**
links: []
supersedes: []
by:
  agent: a15
  task: bot-core
  branch: master
created: 2026-12-26T00:45:48Z
---

Writes (api -X, pr create, pr review) are only logged to calls.log; pr create prints https://github.com/o/r/pull/77. glab.sh now also fakes `mr note` and `mr create`. See forge/bot_tests.rs for the harness.
