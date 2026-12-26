---
id: 01MAQY1B0J49R2AYYJT0Y2BM32
kind: decision
title: Bot e2e lane runs only for same-repo PRs or PR authors with write access; unknown PR meta counts as a fork
about:
- crates/jg-cli/src/bot/review.rs
- crates/jg-cli/src/forge.rs
- crates/jg-cli/src/forge/**
links: []
supersedes: []
by:
  agent: a16
  task: bot-review
  branch: master
created: 2026-12-26T01:04:26Z
---

e2e executes PR code. review::e2e_allowed(meta, can_write(meta.author)); Forge::pr_meta default (unsupported) or an error falls back to fork=true, author empty, so e2e is skipped. Code/security lanes are read-only and always allowed.
