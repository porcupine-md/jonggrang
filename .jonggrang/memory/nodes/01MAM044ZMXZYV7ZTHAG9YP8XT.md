---
id: 01MAM044ZMXZYV7ZTHAG9YP8XT
kind: decision
title: 'Picker model presets never invent model names: only the team file''s selections plus valid efforts'
about:
- crates/jg-cli/src/onboard/model.rs
links: []
supersedes: []
by:
  agent: a12
  task: onboard-harness-picker
  branch: master
created: 2026-12-24T12:23:58Z
---

Model/effort list = harness default, the row's current and original Sel, team agents and profiles with that harness, then each Effort::ALL entry that team::check_selection accepts with no model, then Custom…. Keep it that way: the task forbade hard-coded model names.
