---
id: 01MAGPZYHYFWQAPM219W93SA83
kind: convention
title: 'identity-guard: security::IDENTITY_VARS lists the env vars agents may not clear/override when running jonggrang'
about:
- crates/jg-hook/src/security.rs
- crates/jg-hook/src/decide.rs
links: []
supersedes: []
by:
  agent: a11
  task: pane-guard-holes
  branch: master
created: 2026-12-23T05:46:40Z
---

check_identity_override (jg-hook security.rs, policy 'identity-guard', managed agents only) fires when any segment runs a program with basename jonggrang and any segment does VAR=…, env -u/-i/-/--unset, unset, export (-n), declare/typeset/local/readonly to one of these vars. If a new env var starts carrying identity, add it to IDENTITY_VARS.
