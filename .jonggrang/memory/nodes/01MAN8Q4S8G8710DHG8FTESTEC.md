---
id: 01MAN8Q4S8G8710DHG8FTESTEC
kind: gotcha
title: Homebrew on ubuntu runners is preinstalled but not on PATH
about:
- .github/workflows/**
links: []
supersedes: []
by:
  agent: a11
  task: homebrew-tap
  branch: master
created: 2026-12-25T00:13:23Z
---

Add /home/linuxbrew/.linuxbrew/bin to GITHUB_PATH before calling brew (homebrew-check.yml does this). macOS runners have brew on PATH.
