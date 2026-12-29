---
id: 01MAZTJ465PB7X2M3WARPS308A
kind: gotcha
title: C SDK results live in the caller's line buffer; answers larger than it fail with JG_ETOOBIG
about:
- sdk/c/**
links: []
supersedes: []
by:
  agent: a56
  task: sdk-c
  branch: master
created: 2026-12-29T02:37:37Z
---

jg_call unescapes the tool text in place in c->line, valid until the next call. jg-posix uses 16 KiB; the ESP examples 6 KiB, so big team_status boards need a larger buffer.
