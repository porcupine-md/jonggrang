---
id: 01MB64KP4W7VTVQYEZR5H7ME09
kind: gotcha
title: Changing docs/api/jonggrang-api.json also requires regenerating sdk/ts tools.gen.ts and sdk/python _tools.py
about:
- docs/api/**
- crates/jg-mcp/src/operator_spec.rs
- crates/jg-mcp/src/operator.rs
- sdk/ts/src/tools.gen.ts
- sdk/python/src/jonggrang_sdk/_tools.py
links: []
supersedes: []
by:
  agent: a88
  task: op-connection-info
  branch: master
created: 2026-12-31T13:28:41Z
---

gen_api.py only covers Rust/C. Also run `cd sdk/ts && node scripts/gen.mjs` and `python3 sdk/python/scripts/gen.py` (in a git-archive HEAD copy; symlink sdk/ts/node_modules), lease_extend both outputs and commit them, or main CI's --check goes red.
