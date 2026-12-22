---
id: 01MAFAXF415TH178V95QPWSSKF
kind: convention
title: 'automations/report extension points: automate.rs and report.rs own their logic; main/engine/team need no edits'
about:
- crates/jg-cli/src/automate.rs
- crates/jg-cli/src/report.rs
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a6
  task: cli-scaffold-c
  branch: master
created: 2026-12-22T16:56:21Z
---

Team.automations: automate::Config (serde default, skipped while is_default) is validated via automate::validate(cfg, src) from Team::validate; use crate::team::key_line(src, "automations", field) for line numbers. Engine.automate: automate::State, automate::tick(p, h, agents, eng) runs each round after autoscale::tick (load the team with Team::load_or_default like autoscale). `jonggrang report` calls report::run(p, &ReportArgs, json) -> Result<()>; add flags as fields of ReportArgs.
