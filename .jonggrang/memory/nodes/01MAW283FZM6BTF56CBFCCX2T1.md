---
id: 01MAW283FZM6BTF56CBFCCX2T1
kind: decision
title: 'Review authority lives in jg_mcp::tools_review::authority: reviewer=lane, lead/human/operator=whole task'
about:
- crates/jg-mcp/src/tools_review.rs
- crates/jg-cli/src/reviewflow/**
- crates/jg-mcp/src/operator*
links: []
supersedes: []
by:
  agent: a48
  task: review-cli-2
  branch: master
created: 2026-12-27T15:35:00Z
---

Reviewer::Lane(id) uses review_*_lane; Reviewer::Lead(label) uses Ledger::lead_approve/lead_reject (every lane at once; passing a lane is refused). The CLI (`jonggrang review`), team MCP review_* and operator review tools all go through approve()/reject()/next()/awaiting(); don't add review logic elsewhere.
