---
id: 01MAQ0D3FBMEYGBDFZ17ZSMDX7
kind: gotcha
title: 'An isolated gate worktree has tracked files only: ignored helpers the gate needs go in gate.isolate_copy'
about:
- crates/jg-core/src/gate/**
- jonggrang.yaml
- docs/guards.md
links: []
supersedes: []
by:
  agent: a7
  task: gate-isolate
  branch: master
created: 2026-12-25T16:26:34Z
---

This repo's gate runs .jonggrang/check-doc-links.py, which /.jonggrang/* ignores. The default isolate_copy [.jonggrang/*.py, .jonggrang/*.sh] covers it. A gate that needs other untracked files fails in isolation unless they are listed there.
