---
id: 01MAQYW06FKTWQ63FAA1HX3GS7
kind: decision
title: Cleanup deletes a merged branch only when it has no commits after pickup's pushed sha (Entry.pushed)
about:
- crates/jg-cli/src/bot/**
links: []
supersedes: []
by:
  agent: a18
  task: bot-cleanup
  branch: master
created: 2026-12-26T01:19:00Z
---

Pickup teams keep running after the PR opens (relay can ask for more), but open_pr pushes once. Entry.pushed records HEAD read before that push; cleanup runs git log pushed..branch and keeps the branch (with an issue comment) when non-empty or when pushed is unknown.
