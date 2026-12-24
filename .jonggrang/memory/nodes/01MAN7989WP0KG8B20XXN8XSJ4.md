---
id: 01MAN7989WP0KG8B20XXN8XSJ4
kind: gotcha
title: Bash/python snippets that read /proc/*/environ are denied as an env dump; edit such code with Edit/Write
about:
- crates/jg-cli/tests/**
- crates/jg-cli/src/e2e/**
links: []
supersedes: []
by:
  agent: a13
  task: e2e-smoke-flake
  branch: master
created: 2026-12-24T23:48:19Z
---

The secrets hook blocks inline interpreter code containing 'environ', even in a heredoc that only writes test source. Use the Write/Edit tools for that file.
