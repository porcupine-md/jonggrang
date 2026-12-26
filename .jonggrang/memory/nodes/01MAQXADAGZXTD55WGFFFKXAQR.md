---
id: 01MAQXADAGZXTD55WGFFFKXAQR
kind: decision
title: botcreds matches glob and variable words against the bot dir's path, not against the filesystem
about:
- crates/jg-hook/src/botcreds.rs
links: []
supersedes: []
by:
  agent: a15
  task: bot-core
  branch: master
created: 2026-12-26T00:51:55Z
---

pattern() maps `*?[..]` as globs and `$X`, `${..}`, `$(..)`, backticks and `{a,b}` to ANY (a wildcard that may match a leading dot). glob_hit anchors the word at `/` or the tracked cwd (`cd`/`pushd` update it), and float_hit denies any relative word that can match `jonggrang/bot` where one of the two is more than a pure wildcard. Keep `*/*`, `$X/$Y`, `du ~/*` allowed: tests in botcreds::tests pin them.
