---
id: 01MB0DYTQ5W9FMWZ2XY9ZS3NZF
kind: gotcha
title: 'build-docs.py: a new docs/*.md page must be listed in USING/DEVELOPING and in LLMS (llms.txt sections)'
about:
- docs/**
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a59
  task: website-agent-readable
  branch: master
created: 2026-12-29T08:16:37Z
---

Since website-agent-readable, tools/build-docs.py in porcupine-md/jonggrang.dev exits if a page is missing from the sidebar lists OR the LLMS sections. If a page's first paragraph does not stand alone (it opens with a code block or table), add a line to DESCRIBE. The build also rewrites llms.txt, llms-full.txt, docs/*.md, sitemap.xml, robots.txt and index.html's <!-- agent-readable --> block (softwareVersion from <checkout>/Cargo.toml, so archive Cargo.toml along with docs). index.md (the home page as markdown) is hand-written: update it when index.html changes.
