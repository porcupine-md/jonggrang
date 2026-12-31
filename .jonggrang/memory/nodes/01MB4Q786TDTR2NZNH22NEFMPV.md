---
id: 01MB4Q786TDTR2NZNH22NEFMPV
kind: decision
title: Agent hooks beat OSC 7501 (hook_authority_over_program_status)
about:
- candi/src/terminal/state.rs
links: []
supersedes: []
by:
  agent: a72
  task: candi-osc7501
  branch: master
created: 2026-12-31T00:15:27Z
---

Upstream herdr let 7501 override hooks. candi now lets a custom hook, or a full-lifecycle hook that held the pane when 7501 began, decide state and label. 7501 still beats screen detection.
