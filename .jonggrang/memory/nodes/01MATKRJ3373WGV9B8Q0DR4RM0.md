---
id: 01MATKRJ3373WGV9B8Q0DR4RM0
kind: gotcha
title: Bash heredocs mentioning env/docs paths trip the bash guard
about:
- '**'
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-bridge
  branch: master
created: 2026-12-27T02:02:36Z
---

A python heredoc that contained the text of a doc path and the word env was denied by the PreToolUse bash guard as 'runs docs/...' and 'env dumps'. Use Edit for multi-line source edits instead of scripted replacements.
