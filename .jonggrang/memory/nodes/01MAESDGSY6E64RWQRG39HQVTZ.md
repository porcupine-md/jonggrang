---
id: 01MAESDGSY6E64RWQRG39HQVTZ
kind: decision
title: Project root resolution
about:
- crates/jg-cli/src/project.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:33Z
---

Root = --root, else $JG_ROOT, else the nearest ancestor with .jonggrang/ that is not above the git toplevel, else the git toplevel, else cwd. (A stray ~/KOKO/.jonggrang from v1 used to hijack the root.)
