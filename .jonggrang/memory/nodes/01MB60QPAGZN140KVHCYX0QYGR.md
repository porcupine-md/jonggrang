---
id: 01MB60QPAGZN140KVHCYX0QYGR
kind: gotcha
title: A new operator tool needs its ToolDoc in operator_spec::docs() in the same commit, or tools_spec() panics
about:
- crates/jg-mcp/src/operator_spec.rs
- crates/jg-mcp/src/operator.rs
- crates/jg-mcp/src/tests_operator.rs
links: []
supersedes: []
by:
  agent: a91
  task: op-files-git
  branch: master
created: 2026-12-31T12:20:58Z
---

tool_defs_all and operator_spec::docs() must change together. Module-owned docs: add `v.extend(crate::<module>::docs())` in docs(). Also update the hardcoded read-only tool list in tests_operator.rs (the tools/list count now derives from list_tools). Then regenerate: JG_UPDATE_SPEC=1 cargo test -p jg-cli mcpspec and python3 crates/jonggrang-sdk/gen/gen_api.py (writes the Rust generated.rs and sdk/c/src/jg_api.{h,c}).
