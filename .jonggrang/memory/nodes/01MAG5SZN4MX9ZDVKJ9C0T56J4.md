---
id: 01MAG5SZN4MX9ZDVKJ9C0T56J4
kind: gotcha
title: Test fixtures that look like credentials (user:pass@ URLs) trip the secret-leak detector
about:
- crates/**/tests/**
links: []
supersedes: []
by:
  agent: a11
  task: env-scrub
  branch: master
created: 2026-12-23T00:46:18Z
---

The PostToolUse leak scanner flags strings like a database URL with a password in any tool output, test fixtures included. Use password-free placeholders (postgres://h/db) in tests.
