---
id: 01MAET9PVZFX4Z06D78ZY6DAR0
kind: gotcha
title: Status bar 'top-bot/n lines' is still line-based in wrap mode
about:
- crates/jg-view/src/draw.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: view-wrap-scroll
  branch: master
created: 2026-12-22T12:05:56Z
---

bot = scroll + view_h overstates the last line when lines wrap. Wrap mode adds 'line L row R' to the status when inside a line (skip > 0). Fixing bot means counting rows like viewer_rows does.
