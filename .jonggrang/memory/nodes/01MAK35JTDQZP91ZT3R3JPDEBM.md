---
id: 01MAK35JTDQZP91ZT3R3JPDEBM
kind: gotcha
title: wizard MANAGED now includes autoscale and auto_restart_stale
about:
- crates/jg-cli/src/wizard.rs
links: []
supersedes: []
by:
  agent: a12
  task: onboard-tui
  branch: master
created: 2026-12-24T03:57:56Z
---

edit_yaml re-renders those top-level keys when their value changes (comments inside are lost → .bak). Code that changes team.autoscale or auto_restart_stale through the wizard now reaches the file; before, they were never written.
