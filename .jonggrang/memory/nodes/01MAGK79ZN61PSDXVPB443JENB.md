---
id: 01MAGK79ZN61PSDXVPB443JENB
kind: gotcha
title: Every new MCP tool must be named in SKILL.md (jg-cli skill test), and SKILL.md is at its 160-line cap
about:
- crates/jg-mcp/src/**
- crates/jg-cli/assets/skill/SKILL.md
links: []
supersedes: []
by:
  agent: a6
  task: task-cancel
  branch: master
created: 2026-12-23T04:40:46Z
---

skill::tests::every_tool_is_documented asserts each tool_defs() name appears as `name` in SKILL.md; the tools topic is generated, so it needs nothing. With no line to spare, add the tool to an existing table row (task_cancel went into the task_add row). The test runs in jg-cli, so a jg-mcp-only gate will not catch it.
