---
id: 01MB69S6DVTQ7YYVDMF09ETCDE
kind: gotcha
title: jg_hook::security::redact only rewrites known token shapes, not generic key=value pairs
about:
- crates/jg-mcp/src/webhook*.rs
- crates/jg-mcp/src/tests_*.rs
links: []
supersedes: []
by:
  agent: a96
  task: push-webhook
  branch: master
created: 2026-12-31T14:59:04Z
---

It catches AWS keys, JWTs, database URLs with an embedded password and private-key headers. Redaction tests need one of those shapes (see tests_webhook.rs). Bash sed on files with such fixtures can trip the bash guard: use the Edit tool.
