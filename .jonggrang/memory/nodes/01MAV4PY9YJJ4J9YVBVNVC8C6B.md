---
id: 01MAV4PY9YJJ4J9YVBVNVC8C6B
kind: gotcha
title: Bash commands naming protected/tests.rs (or any file whose text names a store path) are denied by the hook
about:
- crates/jg-hook/src/protected/**
- crates/jg-hook/src/botcreds.rs
links: []
supersedes: []
by:
  agent: a45
  task: guard-local-mcp-store
  branch: master
created: 2026-12-27T06:58:49Z
---

The installed hook scans files a Bash command runs/edits (sed -i, etc.) with check_text; the tests contain ~/.config/jonggrang/bot and jonggrang/local-mcp.toml strings, so sed/cat-style commands on them are blocked. Edit them with the Edit/Write tools; format with rustfmt on protected.rs (it follows mod tests;).
