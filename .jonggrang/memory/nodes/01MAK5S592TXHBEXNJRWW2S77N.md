---
id: 01MAK5S592TXHBEXNJRWW2S77N
kind: decision
title: 'up joins an existing team: runtime::team_state + up_action, called by orchestrate::join_running before the wizard'
about:
- crates/jg-cli/src/runtime.rs
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/onboard/up.rs
links: []
supersedes: []
by:
  agent: a11
  task: up-joins-running-session
  branch: master
created: 2026-12-24T04:43:35Z
---

Running = recorded session (runtime.json) pings and workspace.get on the recorded workspace works; Stopped = sessions_dir/<name> exists; else Absent. Skipped for --no-start and --dry-run. Off a TTY, and inside candi (CANDI_SESSION set, as in every e2e step), up only prints 'team already running in session X' and exits 0; it never execs the client there.
