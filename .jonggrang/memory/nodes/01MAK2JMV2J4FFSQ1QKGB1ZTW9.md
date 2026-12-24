---
id: 01MAK2JMV2J4FFSQ1QKGB1ZTW9
kind: module
title: onboard::checks is the machine-check model; render it, don't re-probe
about:
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a12
  task: onboard-checks
  branch: master
created: 2026-12-24T03:47:35Z
---

crates/jg-cli/src/onboard/checks.rs: report(&dyn Probe, team::global_path()) -> Report (tools, harnesses, global_config, binary, candi_known). Install hints live only in INSTALL_HINTS (via hint(name)); a test requires one for every jg_hook::harness::KINDS entry, so adding a harness needs a hint. Tests use a Fake Probe; test names start with onboard_ so the gate filter `cargo test -p jg-cli onboard` picks them up.
