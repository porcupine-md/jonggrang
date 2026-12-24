---
id: 01MAEYE6TZ0V9ZD8SRAJ1E601A
kind: convention
title: Interactive prompts take generic BufRead/Write so they are unit-testable
about:
- crates/jg-cli/src/globalsetup.rs
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: worker-1
  task: t3
  branch: master
created: 2026-12-22T13:18:18Z
---

globalsetup::interview/interactive read answers from any BufRead and write to any Write (stdin/stderr in production, Cursor in tests): empty = default, bad answer asked again, EOF = default. Integration tests have no TTY (Command::output), so the question flow is covered only by these unit tests.
