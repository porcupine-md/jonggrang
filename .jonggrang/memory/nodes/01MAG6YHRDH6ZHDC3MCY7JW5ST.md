---
id: 01MAG6YHRDH6ZHDC3MCY7JW5ST
kind: gotcha
title: Doc text naming env-dump words (printenv, os.environ) in a Bash heredoc is denied; use the Edit tool
about:
- README.md
- ARCHITECTURE.md
- crates/jg-cli/assets/skill/**
links: []
supersedes: []
by:
  agent: a6
  task: plan-d-release
  branch: master
created: 2026-12-23T01:06:16Z
---

The env-dump guard checks the whole command once an interpreter (python3 heredoc) appears, so editing README/ARCHITECTURE text about the guard through a python or sed script is blocked. Edit such text with the Edit tool.
