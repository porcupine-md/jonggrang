---
id: 01MAG45QNFSQQD5QYQ6G4J17TT
kind: gotcha
title: A Bash command that mentions an interpreter plus os.environ/process.env/%ENV anywhere is denied
about:
- crates/jg-hook/**
links: []
supersedes: []
by:
  agent: a11
  task: env-guard
  branch: master
created: 2026-12-23T00:17:46Z
---

interpreter_dump scans the whole command (heredoc bodies included) once any word is python*/node/bun/deno/perl/ruby/awk. Something like `grep process.env src && node x.js`, or a heredoc fixture containing `print(os.environ)`, is blocked. Write such fixtures with Edit/Write, not Bash.
