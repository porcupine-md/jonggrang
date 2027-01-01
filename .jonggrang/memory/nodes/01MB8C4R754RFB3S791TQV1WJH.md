---
id: 01MB8C4R754RFB3S791TQV1WJH
kind: gotcha
title: 'Before using a local port for anoa checks, confirm it serves the site: 8765 was already taken'
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a102
  task: website-landing-refresh
  branch: master
created: 2027-01-01T10:18:49Z
---

python -m http.server failed on 8765 (address in use), and anoa loaded someone else's 404, so the overflow check 'passed' on an empty page. Use a high random port and check with curl | grep for a known id first. Stop your own server by its PID (ss -ltnp), and never pkill anoa, not even with -x: other agents may run anoa too.
