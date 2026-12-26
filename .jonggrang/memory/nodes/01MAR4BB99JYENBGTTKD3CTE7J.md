---
id: 01MAR4BB99JYENBGTTKD3CTE7J
kind: gotcha
title: jonggrang.dev answers /docs/X.html with a 307 to /docs/X; checks must use curl -L
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a21
  task: site-docs-2
  branch: master
created: 2026-12-26T02:54:46Z
---

Cloudflare Workers static assets (default html_handling) redirect .html to clean URLs, and the pages' canonical URLs are the clean ones, so don't turn the redirect off. A gate with curl -fsS (no -L) gets an empty body and fails. The site's sidebar lives in tools/build-docs.py (USING/DEVELOPING) and must list every docs/*.md, in docs/README.md order, or the build exits.
