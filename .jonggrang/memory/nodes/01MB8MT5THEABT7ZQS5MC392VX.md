---
id: 01MB8MT5THEABT7ZQS5MC392VX
kind: gotcha
title: 'e2e confirm_nobody checks need control mode: native-client-api''s tunnel devices pair as full'
about:
- e2e/50-native-client-api.yaml
- e2e/tty_operator.py
links: []
supersedes: []
by:
  agent: a102
  task: op-interactive-tty-5
  branch: master
created: 2027-01-01T12:50:20Z
---

e2e/tty_operator.py runs `jonggrang mcp --operator --mode control` over stdio. Nobody is attached to the sandbox session, so a write to the user's shell P2 is denied with 'nobody attached to confirm'.
