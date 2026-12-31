---
id: 01MB61SWCQ85XRD5NCB3PMFWZS
kind: convention
title: 'Operator git tools: user paths go to git only via operator_files::spec() (:(literal)…), after inside()'
about:
- crates/jg-mcp/src/operator_files.rs
- crates/jg-mcp/src/operator_files/**
links: []
supersedes: []
by:
  agent: a90
  task: op-files-git
  branch: master
created: 2026-12-31T12:39:38Z
---

inside() refuses ':'-prefixed paths (pathspec magic like ':/' escapes the project root); spec() wraps the checked path as :(literal)<rel> ('.' for root) so globs are not interpreted. git grep --no-index accepts it too. New git-calling tools must do the same.
