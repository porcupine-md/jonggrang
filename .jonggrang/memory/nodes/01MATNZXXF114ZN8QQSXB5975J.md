---
id: 01MATNZXXF114ZN8QQSXB5975J
kind: gotcha
title: Full gate here takes ~2.5 min warm but can exceed the 600s task_done limit cold or under load
about:
- candi/**
- crates/**
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-guard
  branch: master
created: 2026-12-27T02:41:35Z
---

candi lib tests (~3950) take ~40s warm; the first local-mcp-guard gate timed out at 600s with nothing failing. If a gate times out without failures, rerun warm before suspecting code.
