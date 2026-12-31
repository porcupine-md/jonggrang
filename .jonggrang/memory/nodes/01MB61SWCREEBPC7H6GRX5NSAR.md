---
id: 01MB61SWCREEBPC7H6GRX5NSAR
kind: gotcha
title: 'git_stage: SECRET_EXCLUDES miss keys; secrets are rolled back from the index after git add'
about:
- crates/jg-mcp/src/operator_files/git.rs
links: []
supersedes: []
by:
  agent: a90
  task: op-files-git
  branch: master
created: 2026-12-31T12:39:38Z
---

The exclude pathspecs only cover env files and the MCP registry. stage() snapshots ls-files --stage before/after and restores each changed entry is_secret() flags (update-index --index-info with the old line, --force-remove if new), reporting them in `refused`.
