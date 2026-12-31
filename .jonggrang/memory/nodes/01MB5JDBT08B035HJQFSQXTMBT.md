---
id: 01MB5JDBT08B035HJQFSQXTMBT
kind: convention
title: 'docs/img SVGs: fixed #f8fafc background rect, system font, .h/.k/.s/.m classes, text as real <text>'
about:
- docs/img/**
links: []
supersedes: []
by:
  agent: a81
  task: peers-illustrations
  branch: master
created: 2026-12-31T08:10:39Z
---

Copy the <defs><style> block from peers-overview.svg. Background-colored rects behind labels that cross lines keep them readable. Check each one by rendering a small HTML page that embeds it with anoa --headless --port 93xx --ephemeral, then `anoa --port N open file://…` and `anoa --port N screenshot --full out.png`; kill $P afterwards. PIL isn't installed, so look at the full PNG.
