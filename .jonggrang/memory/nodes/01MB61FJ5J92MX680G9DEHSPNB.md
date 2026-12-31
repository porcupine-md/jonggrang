---
id: 01MB61FJ5J92MX680G9DEHSPNB
kind: gotcha
title: Regenerating docs/api.md picks up other agents' uncommitted operator_spec changes
about:
- crates/jg-cli/src/mcpspec.rs
- docs/api.md
- docs/api/jonggrang-api.json
links: []
supersedes: []
by:
  agent: a91
  task: t23
  branch: master
created: 2026-12-31T12:34:00Z
---

JG_UPDATE_SPEC=1 cargo test -p jg-cli mcpspec renders from the working tree. Diff docs/api.md before task_done and make sure only your changes are in it; a spec payload string with a literal \n breaks the md table.
