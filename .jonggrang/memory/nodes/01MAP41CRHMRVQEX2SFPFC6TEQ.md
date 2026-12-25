---
id: 01MAP41CRHMRVQEX2SFPFC6TEQ
kind: gotcha
title: The post-tool LEASE VIOLATION can blame a read-only Bash command for another agent's concurrent edits
about:
- crates/**
links: []
supersedes: []
by:
  agent: a11
  task: lease-release-cli
  branch: master
created: 2026-12-25T08:10:51Z
---

A grep plus `rustfmt --check` command was flagged for lead.md and engine.rs, which worker-3 was editing at the time. Check that your command really wrote nothing before undoing anything. Never restore another agent's file.
