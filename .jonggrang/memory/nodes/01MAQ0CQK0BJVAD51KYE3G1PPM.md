---
id: 01MAQ0CQK0BJVAD51KYE3G1PPM
kind: gotcha
title: jg_hook::security::redact misses token shapes such as ghp_...; also check looks_secret
about:
- crates/jg-cli/src/notify.rs
- crates/jg-hook/src/security.rs
links: []
supersedes: []
by:
  agent: a14
  task: notify-events
  branch: master
created: 2026-12-25T16:26:22Z
---

notify::clean redacts, then hides the whole line when looks_secret still matches. Use the same pair for any user-facing text built from agent prose.
