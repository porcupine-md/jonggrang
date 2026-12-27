---
id: 01MAWZ1KERWK9YA3BWWHXZ2RDV
kind: gotcha
title: The live team may run a global team file whose tabs differ from the workspace
about:
- crates/jg-cli/src/placement/**
- crates/jg-cli/src/agentcmd/revive.rs
links: []
supersedes: []
by:
  agent: a50
  task: viewer-restart-live
  branch: master
created: 2026-12-27T23:58:16Z
---

runtime.json team_config can point at ~/.config/jonggrang/jonggrang.yaml (e.g. files+git only) while a changes/issues tab exists. Don't decide 'is this a viewer' from the team file's tabs alone: layout reset uses Survey.viewers (pane.launch record, or first pane of a viewer-named tab).
