---
id: 01MB4RQ8X4PY35D0MZYDCSDA0V
kind: gotcha
title: Never partial-commit main.rs `mod x;` without x.rs; it breaks other tasks' isolated gates
about:
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: a71
  task: agent-auto-resume
  branch: master
created: 2026-12-31T00:41:41Z
---

A lease_release commit of crates/jg-cli/src/main.rs that adds `mod x;` while x.rs is still uncommitted makes HEAD fail to build, so every other task's isolated gate fails. Commit the module file in the same partial commit (lease_extend it), or add the mod line only once the file is ready.
