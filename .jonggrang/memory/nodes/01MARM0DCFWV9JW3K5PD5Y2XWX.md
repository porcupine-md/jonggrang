---
id: 01MARM0DCFWV9JW3K5PD5Y2XWX
kind: gotcha
title: 'Hook context hints for Claude must go in post_tool: PreToolUse allow drops additionalContext'
about:
- crates/jg-hook/src/**
links: []
supersedes: []
by:
  agent: a33
  task: large-read-hint
  branch: master
created: 2026-12-26T07:28:24Z
---

large-read-hint pushes its hint into st.contexts in post_tool. A context attached to a pre_tool allow is not shown to Claude, so hint-style (non-blocking) policies belong in post_tool.
