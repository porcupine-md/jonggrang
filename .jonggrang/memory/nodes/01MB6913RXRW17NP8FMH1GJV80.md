---
id: 01MB6913RXRW17NP8FMH1GJV80
kind: convention
title: Regenerating every operator client after a tool change takes four commands
about:
- crates/jg-mcp/src/operator_spec.rs
- crates/jg-mcp/src/operator_candi.rs
- docs/api.md
links: []
supersedes: []
by:
  agent: a94
  task: seen-branch
  branch: master
created: 2026-12-31T14:45:55Z
---

JG_UPDATE_SPEC=1 cargo test -p jg-cli mcpspec (docs/api.md + jonggrang-api.json); python3 crates/jonggrang-sdk/gen/gen_api.py (Rust generated.rs + C); (cd sdk/python && python3 scripts/gen.py); (cd sdk/ts && node scripts/gen.mjs). Also add the tool to docs/sdk.md's coverage table and, if read-only, to tests_operator.rs read_only_lists_only_read_tools.
