---
id: 01MAPWTWGQHYXXTKAJ6FCSDZDX
kind: gotcha
title: 'Agent panes (Claude Code, pi) grab the mouse: candi drag-select and ''Send to lead…'' only work in non-agent panes'
about:
- docs/guide.md
- candi/src/client/shell/**
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a12
  task: anim-quote-guide
  branch: master
created: 2026-12-25T15:24:12Z
---

Claude Code and pi turn on mouse reporting, so candi forwards drags to them (candi/src/client/shell/mouse.rs: hit.mouse_reporting) and makes no selection. Claude copies via OSC 52 itself, which candi does not record as last_copy. In recordings, select in a shell pane (ctrl+b - under the lead) or use copy mode (ctrl+b [, v, y) then ctrl+b y.
