---
id: 01MAPDBPCT028XJ5W6HNPVV0A1
kind: fact
title: 'jonggrang.dev: static site in porcupine-md/jonggrang.dev, Workers Builds deploys main via wrangler.jsonc'
about:
- docs/**
links: []
supersedes: []
by:
  agent: a11
  task: website-update
  branch: master
created: 2026-12-25T10:53:45Z
---

Front page = index.html. Docs pages docs/*.html are generated from this repo's docs/ by tools/build-docs.py (needs markdown-it-py; refuses when a page is missing from its sidebar list) and committed. A push with no 'Workers Builds: jonggrang' check run means the Cloudflare Git connection is off (happened Dec 2026). See docs/release.md#website.
