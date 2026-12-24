---
id: 01MAG5FEX7TAT40PA8C4VPSJ0J
kind: decision
title: Default candi session is per project, claimed via <candi config>/sessions/<name>/jonggrang-root
about:
- crates/jg-cli/src/runtime.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: project-session
  branch: master
created: 2026-12-23T00:40:33Z
---

runtime::default_session(root, claim) gives the slug of the dir name, or slug-<fnv6> when the claim file names another root or the dir exists unclaimed. Only `up` claims (claim=true); lookups like attach and the attach hint pass false. DEFAULT_SESSION is gone.
