---
id: 01MAMDSK7P7PFJJKGYEKMY9XCT
kind: convention
title: 'e2e: kill a spawned client by saved PID: pgrep (expect ''^(\d+)'', save) → kill ${PID} → wait until kill -0 fails'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a13
  task: e2e13-pkill-quotes
  branch: master
created: 2026-12-24T16:22:52Z
---

pkill -f … ; true passes silently when the pattern matches nothing. Save the PID with pgrep first so a bad pattern fails, kill that PID, then `wait: if kill -0 ${PID} 2>/dev/null; then exit 1; fi`. A wait value can't start with `!` (YAML tag). When the pattern is not unique to the test (e.g. attach --remote <host> with no --session), scope it: pgrep -P "$(pgrep -d, -f '^script .*<log>')" -f …
