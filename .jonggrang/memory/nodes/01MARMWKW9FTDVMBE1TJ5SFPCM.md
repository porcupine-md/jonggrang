---
id: 01MARMWKW9FTDVMBE1TJ5SFPCM
kind: gotcha
title: Bash heredocs whose text mentions `--version`/env-like tokens may be denied as an env dump
about:
- '**'
links: []
supersedes: []
by:
  agent: a32
  task: stale-binary-warn
  branch: master
created: 2026-12-26T07:43:49Z
---

A python heredoc editing docs/Rust was denied by the pre-tool hook ('env dumps all env vars'), and the denial even named an unrelated file. Use the Edit tool for such edits.
