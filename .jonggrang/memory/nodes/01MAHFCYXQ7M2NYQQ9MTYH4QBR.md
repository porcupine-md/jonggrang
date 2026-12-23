---
id: 01MAHFCYXQ7M2NYQQ9MTYH4QBR
kind: convention
title: Pi jg_agent_add params must equal MCP agent_add params plus `spec`; tests/pi_ext_model.rs enforces it
about:
- crates/jg-hook/assets/pi-extension.ts
- crates/jg-mcp/src/tools_agent.rs
- crates/jg-hook/tests/pi_ext_model.rs
links: []
supersedes: []
by:
  agent: a12
  task: pi-ext-model-2
  branch: master
created: 2026-12-23T12:53:12Z
---

When adding a param to agent_add in crates/jg-mcp/src/tools_agent.rs, add it to jg_agent_add in pi-extension.ts too, or pi_agent_add_params_match_mcp fails. The test parses jg-mcp source text (not a dependency) so keep one `"key": {` per line in the json! schema and `key: Type.…` per line in the TS object.
