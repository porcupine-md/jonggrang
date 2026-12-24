---
id: 01MAFC41KP56CCDEKQ68T8XTXE
kind: gotcha
title: Bash commands whose text names a sensitive glob (*.key, .env*) are denied by the security hook
about:
- crates/jg-hook/tests/**
- crates/jg-hook/src/security.rs
links: []
supersedes: []
by:
  agent: a7
  task: opencode-adapter
  branch: master
created: 2026-12-22T17:17:25Z
---

security::check_secret_file_read_for scans the whole Bash command, so a `sed -i` that edits a test fixture containing "*.key" is denied. Edit such fixtures with the Edit/Write tools, which are checked by file path only.
