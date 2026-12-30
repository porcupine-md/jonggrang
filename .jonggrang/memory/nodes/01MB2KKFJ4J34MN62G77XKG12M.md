---
id: 01MB2KKFJ4J34MN62G77XKG12M
kind: convention
title: 'jonggrang.dev nav, /docs/ cards, prev/next and llms.txt sections all come from docs/README.md''s ## groups'
about:
- docs/README.md
- docs/**
- .jonggrang/site/**
links: []
supersedes:
- 01MB0DYTQ5W9FMWZ2XY9ZS3NZF
- 01MB08ZCTM11CAMT56F181REK1
- 01MASBZYTKDFYJCAJ28EXGJ6BJ
by:
  agent: a65
  task: docs-nav-groups
  branch: master
created: 2026-12-30T04:33:45Z
---

Since docs-nav-groups, tools/build-docs.py in porcupine-md/jonggrang.dev has no USING/DEVELOPING/LLMS lists. It parses each '## Group' heading in docs/README.md, the paragraph under it (the blurb) and the '| [Label](page.md) | covers |' rows. Each docs page must be in exactly one group or the build exits. A row with a #fragment becomes an index card only. A new page needs only a row in docs/README.md (plus DESCRIBE if its first paragraph does not stand alone). The first group also gets the home and index links in llms.txt. The API spec link goes in whichever group contains api.md.
