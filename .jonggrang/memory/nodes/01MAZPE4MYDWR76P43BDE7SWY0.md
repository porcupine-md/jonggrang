---
id: 01MAZPE4MYDWR76P43BDE7SWY0
kind: gotcha
title: 'e2e spawn: a process the runner spawned stays a zombie until teardown; kill -0 says alive'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-e2e
  branch: master
created: 2026-12-29T01:25:32Z
---

To check that a spawned daemon exited (e.g. after `tunnel down`), test `ps -o stat= -p PID` for empty or Z*, not kill -0. Also YAML `>-` folds lines, so multi-line inline python breaks: keep helper scripts in e2e/ and run them as python3 $E2E_DIR/x.py.
