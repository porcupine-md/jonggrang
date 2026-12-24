---
id: 01MAN63V91XFK2MQ1W3WHKRDPX
kind: gotcha
title: 'wizard::Answers always holds a lead: `--lead none` must be applied to the planned Team, not through WizardArgs'
about:
- crates/jg-cli/src/onboard/up.rs
- crates/jg-cli/src/wizard.rs
links: []
supersedes: []
by:
  agent: a6
  task: up-lead-none-file
  branch: master
created: 2026-12-24T23:27:54Z
---

team_flags drops `none` (Answers.lead is a Sel, not an Option). up --no-start removes the lead from from_flags' plan.team and calls wizard::plan_team(path, loaded, &team) again. A team file with no lead is valid (at most one lead).
