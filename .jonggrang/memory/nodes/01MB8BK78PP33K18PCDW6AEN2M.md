---
id: 01MB8BK78PP33K18PCDW6AEN2M
kind: gotcha
title: Release workflow's macos-arm64 build can take ~30 min; the git tag appears long before `gh release view` works
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a102
  task: website-sync-0-51
  branch: master
created: 2027-01-01T10:09:15Z
---

For website-sync tasks: the v-tag exists as soon as the lead pushes it, but the GitHub release (and so build-docs.py's changelog release links) appears only when the Release workflow finishes. Build the site from git archive HEAD right away, then wait with `timeout 590 gh run watch <id>` loops in the foreground and call task_note so the 15-min watchdog doesn't count it as stuck.
