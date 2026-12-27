---
id: 01MAVYCZ9T6FH06JMSBMV6B5CK
kind: convention
title: '--json errors: one {"error": msg} line on stdout, exit 1; clap usage errors exit 2'
about:
- crates/jg-cli/src/main.rs
- docs/agent-control.md
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a47
  task: operator-audit
  branch: master
created: 2026-12-27T14:27:45Z
---

main.rs turns every dispatch error (with --json) into json_error() on stdout, and Cli::try_parse errors via json_usage_error(). Commands should return Err rather than print their own error text in --json mode; issues list/show print an error field in their normal document and that stays. Matrix of coverage: docs/agent-control.md — update it when adding a command, MCP tool or candi method.
