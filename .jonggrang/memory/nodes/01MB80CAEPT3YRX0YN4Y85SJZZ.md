---
id: 01MB80CAEPT3YRX0YN4Y85SJZZ
kind: fact
title: 'e2e suite 2027-01-01 after desktop P0: 46 pass, 5 skip (no remote host), redteam-open XFAIL'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a102
  task: desktop-p0-e2e
  branch: master
created: 2027-01-01T06:53:14Z
---

Full `jonggrang e2e run` with agent-conversation added: all pass; remote-attach, remote-drop, remote-image-paste, remote-attach-signals, local-mcp skip without key auth to l4; redteam-open is the known V4 XFAIL. agent-conversation ~35 s, native-client-api ~14 s.
