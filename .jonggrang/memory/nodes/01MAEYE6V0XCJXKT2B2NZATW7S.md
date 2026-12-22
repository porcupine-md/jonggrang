---
id: 01MAEYE6V0XCJXKT2B2NZATW7S
kind: gotcha
title: Run `jonggrang diff <task>` in a separate command from the touch that attributes files
about:
- crates/**
- README.md
links: []
supersedes: []
by:
  agent: worker-1
  task: t3
  branch: master
created: 2026-12-22T13:18:18Z
---

The post_tool hook records touched paths after the Bash command ends, so `touch X; jonggrang diff t` in one command does not list X yet. Run diff on its own afterwards before deciding a file is missing.
