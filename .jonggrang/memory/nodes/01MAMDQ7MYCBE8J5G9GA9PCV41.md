---
id: 01MAMDQ7MYCBE8J5G9GA9PCV41
kind: gotcha
title: 'e2e: shell ${X:-default} inside single quotes is never expanded; a pkill -f ''…${JG_E2E_REMOTE:-l4}…'' matches nothing'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: remote-paste-e2e
  branch: master
created: 2026-12-24T16:21:35Z
---

The runner does not expand ${X:-default}, and single quotes stop the shell from expanding it too, so the pattern stays literal. Use double quotes. Anchor with ^[^ ]*jonggrang so pkill does not also kill the step's own sh -c, whose cmdline contains the pattern.
