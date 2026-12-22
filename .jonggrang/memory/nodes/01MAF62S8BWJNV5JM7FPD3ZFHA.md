---
id: 01MAF62S8BWJNV5JM7FPD3ZFHA
kind: gotcha
title: 'Team has an `autoscale` field: set it in Team literals; a block equal to the default is not validated nor written'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/globalsetup.rs
- crates/jg-cli/tests/team.rs
links: []
supersedes: []
by:
  agent: a5
  task: autoscale
  branch: master
created: 2026-12-22T15:31:52Z
---

Team.autoscale is `#[serde(default, skip_serializing_if = "Autoscale::is_default")]`, so a file without the block parses to the default and `up --json`/`save` omit it (tests compare file vs default JSON). Validation runs only when the block differs from the default, so a default min_workers: 1 is never held against a max_agents: 1 team. Any `Team { .. }` literal (globalsetup.rs to_team) must now set `autoscale`; mapping-style blocks report errors via key_line(src, section, field) like line_of does for lists.
