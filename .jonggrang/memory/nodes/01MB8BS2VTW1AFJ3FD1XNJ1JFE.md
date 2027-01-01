---
id: 01MB8BS2VTW1AFJ3FD1XNJ1JFE
kind: fact
title: 'Measure SVG text overflow with anoa headless: open file://…svg, eval getBBox() on <text>'
about:
- docs/img/**
links: []
supersedes: []
by:
  agent: a111
  task: svg-stale-status-text
  branch: master
created: 2027-01-01T10:12:27Z
---

anoa --headless --port N --quiet --ephemeral, then anoa --port N open file:///abs/x.svg and anoa --port N eval "[...document.querySelectorAll('text')].map(t=>t.getBBox())". Compare the extents with the enclosing rect or the viewBox.
