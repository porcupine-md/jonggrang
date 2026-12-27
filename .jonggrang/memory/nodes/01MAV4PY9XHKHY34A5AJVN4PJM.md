---
id: 01MAV4PY9XHKHY34A5AJVN4PJM
kind: module
title: 'jg-hook protected.rs: one guard for every credential store in the jonggrang config dir'
about:
- crates/jg-hook/src/protected.rs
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

crates/jg-hook/src/protected.rs holds Store{kind,path} for the bot dir and local-mcp.toml; add a new store by adding a Kind (text regex, denial, owns(name)) and an entry in Store::all(). botcreds.rs only keeps dir()/forge_dir() and re-exports check_text/check_path/check_command, which check all stores (security.rs scan_script uses botcreds::check_text).
