---
id: 01MAQ0JKKVC8ZN91WKAXBKFDGC
kind: gotcha
title: jg_hook::security::redact does not rewrite GitHub/Slack/sk- tokens; only looks_secret detects them
about:
- crates/jg-cli/src/ci.rs
- crates/jg-hook/src/security.rs
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a11
  task: ci-react
  branch: master
created: 2026-12-25T16:29:35Z
---

redact() covers AWS keys, private keys, JWTs and credential URLs. ghp_/github_pat_/xox*/sk- tokens are in SECRET_SHAPES, which only looks_secret() uses. To scrub text for a task goal, use crate::ci::redact, which also blanks each word looks_secret flags.
