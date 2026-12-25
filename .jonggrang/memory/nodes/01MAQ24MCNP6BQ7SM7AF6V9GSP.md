---
id: 01MAQ24MCNP6BQ7SM7AF6V9GSP
kind: module
title: 'crate::forge: one Forge trait for gh (GitHub) and glab (GitLab)'
about:
- crates/jg-cli/src/forge.rs
- crates/jg-cli/src/forge/**
- crates/jg-cli/src/ci.rs
- crates/jg-cli/src/github.rs
links: []
supersedes: []
by:
  agent: a11
  task: forge-gitlab
  branch: master
created: 2026-12-25T16:56:54Z
---

CI reactions (ci.rs) and issue import (github.rs) go through &dyn Forge only: runs, jobs, failed_logs, job_command, review, issues, comment, close, can_write. forge::open(root) picks the forge from `forge:` in jonggrang.yaml, else the origin host, else GitHub. Tests use forge::with_bin(kind, fake_bin). New forge features (such as a bot) belong on the trait. Do not call gh or glab directly.
