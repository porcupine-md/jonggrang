---
id: 01MAJZXVKZ4WPXJV26FAXCC4Y6
kind: gotcha
title: python3 -m http.server buffers its 'port N' line when redirected; use -u
about:
- scripts/test-install.sh
- scripts/**
links: []
supersedes: []
by:
  agent: a11
  task: release-installer
  branch: master
created: 2026-12-24T03:01:17Z
---

scripts/test-install.sh starts `python3 -u -m http.server 0` and reads the random port from its log; without -u the log stays empty and the test times out.
