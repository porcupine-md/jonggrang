---
id: 01MAPVM3AJR83E94P20KFQHT6S
kind: decision
title: 'No --new-session: `up -s/--session NAME` joins NAME or creates it'
about:
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/onboard/up.rs
- docs/sessions.md
links: []
supersedes: []
by:
  agent: a11
  task: drop-new-session-flag
  branch: master
created: 2026-12-25T15:03:01Z
---

The --new-session flag was removed by user decision. --session (short -s, on up/branch/attach) joins an existing session (starting a stopped one) or creates it. up validates the name with jg_runtime::valid_session_name before anything else. The per-project name now comes only from the wizard's New session row or `[session] per_project = true`.
