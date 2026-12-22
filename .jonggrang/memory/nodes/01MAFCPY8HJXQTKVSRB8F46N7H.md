---
id: 01MAFCPY8HJXQTKVSRB8F46N7H
kind: convention
title: Per-run project trust is Spec::trust_args(root); agent_args(kind, yolo, root) appends it only when yolo
about:
- crates/jg-hook/src/harness/**
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/agentcmd.rs
links: []
supersedes: []
by:
  agent: a11
  task: codex-trust-wire
  branch: master
created: 2026-12-22T17:27:44Z
---

A harness that needs the project root at launch (Codex trust override) sets Spec.trust_args. orchestrate::agent_args passes it only when trust is granted (up without --ask; agent add always). Claude and pi use None: Claude's trust dialog is auto-answered by orchestrate::settle instead.
