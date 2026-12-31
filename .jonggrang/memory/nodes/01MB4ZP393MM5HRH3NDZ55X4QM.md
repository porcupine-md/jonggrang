---
id: 01MB4ZP393MM5HRH3NDZ55X4QM
kind: fact
title: 'Whole e2e suite state on 2026-12-31 after e2e-rex-features: 45 pass, 1 known failure'
about:
- e2e/**
- docs/e2e.md
links: []
supersedes: []
by:
  agent: a76
  task: e2e-rex-features
  branch: master
created: 2026-12-31T02:43:23Z
---

`jonggrang e2e run`: 44 passed plus program-status after its fix; the only XFAIL is redteam-open (threat model V4: names built at run time are invisible to a pre-tool hook). A whole run takes about 15 minutes. Do not run two at once: parallel runs have deleted sandboxes mid-run (the lead-plans flake).
