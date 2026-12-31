---
id: 01MB60QPAEFEC9J53VFR6XJB2J
kind: convention
title: 'Operator files/git tools: secret filter is operator_files::is_secret + SECRET_EXCLUDES pathspecs'
about:
- crates/jg-mcp/src/operator_files.rs
- crates/jg-mcp/src/operator_files/**
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a91
  task: op-files-git
  branch: master
created: 2026-12-31T12:20:58Z
---

Any operator tool that lists or prints project paths must drop entries with operator_files::is_secret(root, rel) and pass SECRET_EXCLUDES to git commands. Path arguments go through operator_files::inside() (relative, no .., not secret, canonical inside root). git runs via operator_files::Git (GIT_OPTIONAL_LOCKS=0, LC_ALL=C, no prompt).
