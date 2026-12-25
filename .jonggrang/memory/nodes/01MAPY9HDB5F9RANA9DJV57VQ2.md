---
id: 01MAPY9HDB5F9RANA9DJV57VQ2
kind: decision
title: 'up asks for a session only when none is known: runtime::project_known_session decides'
about:
- crates/jg-cli/src/onboard/up.rs
- crates/jg-cli/src/runtime.rs
links: []
supersedes: []
by:
  agent: a12
  task: up-session-picker-always
  branch: master
created: 2026-12-25T15:49:40Z
---

On a terminal, up shows the Session picker (UpWizard::session_only) or the wizard's Session step only when no -s, no $CANDI_SESSION, no branch, no --default/--no-interactive/--dry-run/--no-start, and project_known_session(root) is None (recorded session alive or stopped with state). Use the same helper anywhere else that must answer 'does this project already have a session'.
