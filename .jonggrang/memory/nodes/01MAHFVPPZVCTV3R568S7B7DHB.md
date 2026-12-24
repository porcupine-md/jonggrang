---
id: 01MAHFVPPZVCTV3R568S7B7DHB
kind: module
title: candi Settings "team" section lives in client/shell/settings/team.rs (child of settings.rs; shell.rs is not needed)
about:
- candi/src/client/shell/settings*
- candi/src/client/shell/settings/**
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a7
  task: candi-team-settings-2
  branch: master
created: 2026-12-23T13:01:15Z
---

TeamSettings (boxed in ClientSettingsOverlay.team) holds harness rows, the loaded/edited TeamForm and an inline TextEditor; rows() defines the selectable lines and settings.selected indexes them. Jobs use JonggrangPurpose::TeamHarnesses/TeamShow/TeamSet; their outcomes go to complete_team_job (intercepted in the Poll branch and finish_jonggrang).
