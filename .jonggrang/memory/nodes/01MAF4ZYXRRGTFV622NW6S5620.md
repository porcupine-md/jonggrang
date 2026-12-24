---
id: 01MAF4ZYXRRGTFV622NW6S5620
kind: gotcha
title: A heredoc whose text includes a memory write is blocked by the MEMORY GUARD
about:
- crates/jg-hook/**
links: []
supersedes: []
by:
  agent: a4
  task: t6
  branch: master
created: 2026-12-22T15:12:51Z
---

bashwatch::memory_write scans the whole command, heredoc bodies included. A test string like `echo x > .jonggrang/memory/nodes/a.md` inside a `python3 - <<EOF` script is blocked in pre_tool. Put such edit scripts in a scratch file and run that, or use the Edit tool.
