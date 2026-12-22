---
id: 01MAESDGSHQ82RT813S23F8YT4
kind: convention
title: Git from the viewer
about:
- crates/jg-view/src/gitdata.rs
- crates/jg-view/src/gitview.rs
- crates/jg-view/src/patch.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:33Z
---

Reads use --no-optional-locks so the viewer never blocks agents' git commands. Network ops run on a background thread with GIT_TERMINAL_PROMPT=0 and GIT_EDITOR=true. Every destructive op is behind a confirm; force push only as force-with-lease after a rejected push.
