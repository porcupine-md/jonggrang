---
id: 01MAK3QS5VP43K52SGYRDGNX1Z
kind: convention
title: 'Onboard.only overrides the field list: reuse the onboard model for subsets of fields'
about:
- crates/jg-cli/src/onboard/model.rs
- crates/jg-cli/src/onboard/tui.rs
- crates/jg-cli/src/onboard/up.rs
links: []
supersedes: []
by:
  agent: a12
  task: up-wizard-2
  branch: master
created: 2026-12-24T04:07:52Z
---

UpWizard sets team.only = team_fields() and keeps team.cursor = usize::MAX when the cursor is on its own rows, so tui::field_lines (pub(crate)) highlights nothing and toggle/edit act on nothing.
