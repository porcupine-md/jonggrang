---
id: 01MARMK9C5PWQSTDQSE635HAQ4
kind: gotcha
title: jg-mcp tools that open SqliteLedger must check db_path exists first, or tests create crates/jg-mcp/.jonggrang
about:
- crates/jg-mcp/src/**
links: []
supersedes: []
by:
  agent: a31
  task: context-checkpoint
  branch: master
created: 2026-12-26T07:38:43Z
---

tools_list_has_all_tools_with_valid_schemas calls every tool with {} on a FakeLedger whose root is empty (= the crate dir). A tool that opens SqliteLedger before failing on a missing arg creates .jonggrang/state.db there and tests_lease::no_state_db_outside_a_project fails.
