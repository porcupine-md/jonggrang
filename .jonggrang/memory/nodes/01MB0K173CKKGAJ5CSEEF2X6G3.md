---
id: 01MB0K173CKKGAJ5CSEEF2X6G3
kind: gotcha
title: The Rust status example prints a task table, not JSON; the lite example still prints team_status JSON
about:
- e2e/38-sdk.yaml
- crates/jonggrang-sdk/examples/**
links: []
supersedes: []
by:
  agent: a60
  task: sdk-family-e2e-5
  branch: master
created: 2026-12-29T09:45:18Z
---

Since sdk-full-api, crates/jonggrang-sdk/examples/status.rs prints `<id> <status> <who> <title>` rows. e2e expectations must match `^sdk-board-ID\s+queued`, not "tasks": JSON. `tunnel log` shows only the newest 50 events by default: use `-n 1000` in checks that look for early pair lines.
