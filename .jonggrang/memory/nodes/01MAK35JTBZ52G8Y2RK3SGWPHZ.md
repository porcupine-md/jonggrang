---
id: 01MAK35JTBZ52G8Y2RK3SGWPHZ
kind: module
title: 'onboard: model.rs is the pure state, tui.rs draws/keys it, nothing writes until model::apply'
about:
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a12
  task: onboard-tui
  branch: master
created: 2026-12-24T03:57:56Z
---

Onboard::new(team_path, wizard::Loaded, candi_cfg::Loaded, checks::Report, &WizardArgs) pre-fills orig/cur Values; skip() copies the step's fields back from orig. changes() builds the wizard::Plan itself (old = Loaded.src, not a re-read) so tests and snapshots need no real file. tui::key returns Action (Quit/Write/Recheck/Copy) for the terminal loop. Snapshots: src/snapshots/onboard_*.txt, regenerate with UPDATE_SNAPSHOTS=1.
