---
id: 01MAHJCR5BSQ7DF9F7B4Z31SF8
kind: fact
title: Threat model lives at repo-root THREAT-MODEL.md (security-audit-skill format 1); it is a DRAFT until an owner reviews it
about:
- THREAT-MODEL.md
- crates/jg-hook/src/**
- crates/jg-cli/src/pane.rs
- candi/src/api/**
links: []
supersedes: []
by:
  agent: a12
  task: threat-model-draft
  branch: master
created: 2026-12-23T13:45:31Z
---

cloudflare/security-audit-skill reads THREAT-MODEL.md at the root (or docs/threat-model.md, docs/security/threat-model.md, .security/threat-model.md). It does not read .security-audit/. Identifiers S/I/W/V/G are stable: never renumber, mark removed ones (retired). A change that adds a surface/invariant should update the file. Max 250 lines.
