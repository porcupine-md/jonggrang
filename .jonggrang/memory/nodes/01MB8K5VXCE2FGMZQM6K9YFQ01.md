---
id: 01MB8K5VXCE2FGMZQM6K9YFQ01
kind: gotcha
title: 'Isolated gate copy via git archive reuses stale crates from the shared target: touch the sources'
about:
- crates/**
links: []
supersedes: []
by:
  agent: a108
  task: op-agent-calls-project-session-2
  branch: master
created: 2027-01-01T12:21:46Z
---

Workspace crates fingerprint by relative path, and archived files carry old mtimes, so cargo keeps another agent's WIP build of e.g. jg-hook. After `git archive HEAD | tar -x`, run `find crates -name '*.rs' -exec touch {} +` before building with CARGO_TARGET_DIR=<root>/target.
