---
id: 01MAG6J744QX8CPQWM6Z8EG55A
kind: gotcha
title: Bash guard flags heredocs whose text holds the word `env` as a bare word
about:
- crates/**
- candi/**
links: []
supersedes: []
by:
  agent: a11
  task: env-scrub-candi
  branch: master
created: 2026-12-23T00:59:32Z
---

A python heredoc with Rust doc comments like "`=keep` env keys" was denied as an environment dump. Use the Edit tool for such source edits, or avoid a bare `env` word in the heredoc.
