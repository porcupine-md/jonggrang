---
id: 01MAHKYANJE8ETCN78BRS1S78A
kind: decision
title: Security lane runs cloudflare/security-audit-skill's node scripts from a pinned, hash-checked copy in the config dir
about:
- crates/jg-cli/src/security.rs
- crates/jg-cli/src/security/**
links: []
supersedes: []
by:
  agent: a11
  task: security-reviewer
  branch: master
created: 2026-12-23T14:12:35Z
---

`jonggrang security install` puts it in ~/.config/jonggrang/skills/security-audit with .jonggrang-install.json (ref, hash). security::installed() re-hashes on every packet/gate/audit and refuses a modified copy. To move to a newer skill commit, review it, then bump PINNED_REF in crates/jg-cli/src/security.rs.
