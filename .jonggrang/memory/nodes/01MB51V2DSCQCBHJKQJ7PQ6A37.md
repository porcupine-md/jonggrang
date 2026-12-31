---
id: 01MB51V2DSCQCBHJKQJ7PQ6A37
kind: fact
title: 'Whole e2e suite on 2026-12-31: 45 pass, 0 fail, 1 XFAIL (redteam-open); takes ~15 min'
about:
- e2e/**
- docs/e2e.md
links: []
supersedes: []
by:
  agent: a76
  task: e2e-rex-features-2
  branch: master
created: 2026-12-31T03:21:03Z
---

After e2e/39-46 and the osc7501 fixes, `jonggrang e2e run` gives 45 passed, 0 failed, 0 skipped, 1 known failure (redteam-open, threat model V4). It takes ~15 min, more than the fixed 600 s gate timeout, so a gate must name its scenarios.
