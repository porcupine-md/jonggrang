---
id: 01MAPWMSYK5G4SH450JCEKWCEH
kind: fact
title: jg-view header tabs (1 Files 2 Uncommitted 3 Git 4 Changes) take mouse clicks now
about:
- docs/**
- scripts/demo/**
- crates/jg-view/**
links: []
supersedes:
- 01MAN51KRP2RT4G1GB2JANNZG2
by:
  agent: a13
  task: anim-files-diff
  branch: master
created: 2026-12-25T15:20:52Z
---

app.rs handles a click on a header tab in every view (draw::header_tabs / header_hit). In recordings, click_text on '2 Uncommitted' etc. works. A right-click inside candi still opens candi's pane menu unless 'Send right-clicks to pane' is on for that pane, so film diff review with the 'c' key.
