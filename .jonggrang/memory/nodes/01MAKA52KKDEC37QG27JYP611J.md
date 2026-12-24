---
id: 01MAKA52KKDEC37QG27JYP611J
kind: gotcha
title: Bash commands containing `openssl x509/req ... -in/-keyout` are denied as sensitive-file reads
about:
- docs/**
- .github/**
links: []
supersedes: []
by:
  agent: a11
  task: release-fix-signing
  branch: master
created: 2026-12-24T05:59:59Z
---

The secrets hook blocks openssl commands even inside a python heredoc that writes docs text. Edit docs with the Edit tool, and don't expect to generate test certs locally.
