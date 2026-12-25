---
id: 01MAPNCMYT2MZFWDH8M8SGEZKZ
kind: gotcha
title: A real claude lead plans before the user prompts it, from the README and the playbook's todo examples
about:
- crates/jg-cli/assets/skill/**
- crates/jg-cli/src/orchestrate.rs
- e2e/27-lead-plans.yaml
links: []
supersedes: []
by:
  agent: a13
  task: e2e-pi-lead
  branch: master
created: 2026-12-25T13:14:05Z
---

In both real lead-plans runs the claude lead added 3 tasks (a todo app with a CLI and TODO_FILE) about 20s after up, then cancelled them when the goal arrived. The pi lead waited. lead.md now says to plan only from the user's goal; the kickoff text in orchestrate.rs needs the same (task lead-kickoff-wait-goal). E2e checks on a lead's tasks must leave out tasks the lead cancelled itself.
