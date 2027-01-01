---
id: 01MB8D8263G2NY7F97TAPYNW4X
kind: gotcha
title: docs/README.md table rows must link to a top-level docs page, or the site drops them
about:
- docs/README.md
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a102
  task: docs-pro-links-site-4
  branch: master
created: 2027-01-01T10:38:06Z
---

build-docs.py's GROUP_ROW only matches [Label](page.md) without a slash, so a row linking to design/README.md silently disappears from the site's index and nav. Mention design notes in the closing paragraph after the last table instead: index_body renders that paragraph.
