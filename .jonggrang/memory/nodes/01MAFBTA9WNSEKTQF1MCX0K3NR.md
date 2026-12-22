---
id: 01MAFBTA9WNSEKTQF1MCX0K3NR
kind: gotcha
title: Codex loads project .codex/ hooks and MCP config only in a trusted directory, and hooks need hook trust
about:
- crates/jg-hook/src/harness/codex.rs
- crates/jg-cli/src/orchestrate.rs
- crates/jg-runtime/**
links: []
supersedes: []
by:
  agent: a7
  task: codex-adapter
  branch: master
created: 2026-12-22T17:12:06Z
---

Directory trust is a first-run prompt stored in ~/.codex/config.toml (jonggrang never writes it), so the runtime must accept that dialog. Hook trust is bypassed with --dangerously-bypass-hook-trust in both launch modes. Stop output must be JSON or empty (plain text is invalid).
