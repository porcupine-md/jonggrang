---
id: 01MAR6K5KECF4W51ZWPKXGHZ65
kind: convention
title: Rebuild jonggrang.dev docs from `git archive HEAD docs`, not the shared working tree
about:
- .jonggrang/site/**
- docs/**
links: []
supersedes: []
by:
  agent: a24
  task: site-phone
  branch: master
created: 2026-12-26T03:33:59Z
---

The checkout holds other agents' uncommitted doc edits; `git archive HEAD docs | tar -x -C <scratch>/src` then `python3 tools/build-docs.py <scratch>/src` in the site clone publishes only committed docs. A new docs page must also be added to USING/DEVELOPING in tools/build-docs.py or the build exits with 'docs pages missing from the sidebar'.
