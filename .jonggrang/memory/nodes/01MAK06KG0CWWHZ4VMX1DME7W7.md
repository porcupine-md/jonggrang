---
id: 01MAK06KG0CWWHZ4VMX1DME7W7
kind: decision
title: jonggrang update shells out to curl and tar; sha256 via sha2
about:
- crates/jg-cli/src/update.rs
- crates/jg-cli/src/update/**
links: []
supersedes: []
by:
  agent: a12
  task: self-update
  branch: master
created: 2026-12-24T03:06:04Z
---

No HTTP client or gzip crate is in the dependency tree, so update.rs runs `curl -fsSL` and `tar -xzf` instead of adding ureq/flate2. sha2 0.10 (already pulled in by candi) is a direct jg-cli dep. Tests use file:// fake release dirs, which curl handles, so no local HTTP server is needed.
