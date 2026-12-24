---
id: 01MAK6DZT68VK4RTPFZRWT8RYW
kind: module
title: 'team apply: plan in crates/jg-cli/src/team/apply.rs; deferred changes run from restale::tick_with'
about:
- crates/jg-cli/src/team/**
- crates/jg-cli/src/restale.rs
links: []
supersedes: []
by:
  agent: a11
  task: team-apply-config
  branch: master
created: 2026-12-24T04:54:57Z
---

A busy agent's change is stored as meta team.apply.pending.<id>. Each board round, restale::apply_config_changes runs `jonggrang team apply --only <id>` through Restarter::apply_config once the agent has no task and its pane is ready (due_config_changes is pure). It runs before the auto_restart_stale check, so it also works with that setting off.
