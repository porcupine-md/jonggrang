---
id: 01MAFCYQ3Z5NR7BPVNN0GFF8GX
kind: gotcha
title: team::EXAMPLE's commented automations block is tested by uncommenting it
about:
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a7
  task: plan-c-release
  branch: master
created: 2026-12-22T17:31:59Z
---

team::tests::example_automations_block_is_valid takes the lines from `# automations:` up to the next bare `#` line, strips the `# ` prefix and parses EXAMPLE plus that block. Keep the block contiguous (no bare `#` inside) and valid when you edit it.
