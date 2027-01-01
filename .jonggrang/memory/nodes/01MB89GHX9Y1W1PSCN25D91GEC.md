---
id: 01MB89GHX9Y1W1PSCN25D91GEC
kind: gotcha
title: 'jonggrang.dev''s build-docs.py publishes only docs/*.md: docs/design/ notes are not site pages'
about:
- docs/design/**
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a102
  task: docs-tunnel-pro
  branch: master
created: 2027-01-01T09:32:50Z
---

tools/build-docs.py globs docs.glob('*.md'), so docs/design/*.md is neither rendered nor required in docs/README.md groups. Its markdown-it runs with html: True, so inline <a id> anchors work on the site.
