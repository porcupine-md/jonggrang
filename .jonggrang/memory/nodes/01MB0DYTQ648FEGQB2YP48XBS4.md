---
id: 01MB0DYTQ648FEGQB2YP48XBS4
kind: gotcha
title: 'jonggrang.dev _headers: /*.md matches every folder; overlapping rules repeat Content-Type'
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

Workers static assets serve .md as text/markdown and .txt as text/plain without a charset, and do not redirect them (only .html gets the 307). The site's _headers adds charset=utf-8. A second /docs/*.md rule doubled the header to 'text/markdown; charset=utf-8, text/markdown; charset=utf-8'. Edge cache can show old headers for a minute after deploy; add ?x=random to curl.
