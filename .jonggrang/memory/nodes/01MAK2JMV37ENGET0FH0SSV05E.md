---
id: 01MAK2JMV37ENGET0FH0SSV05E
kind: gotcha
title: candi integration status is only reachable by parsing `jonggrang runtime integration status`
about:
- crates/jg-cli/src/onboard/**
- candi/src/cli/integration.rs
links: []
supersedes: []
by:
  agent: a12
  task: onboard-checks
  branch: master
created: 2026-12-24T03:47:35Z
---

candi::integration is pub(crate). checks::parse_candi_status maps lines `label: current|outdated|not installed (...)`; candi labels antigravity `antigravity-cli` and letta `letta (experimental)`. Harnesses candi has no integration for (gemini, crush) are Candi::Unknown.
