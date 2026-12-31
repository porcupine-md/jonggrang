---
id: 01MB4VYNYQ7ZFZN7G6JZWGK84S
kind: gotcha
title: Bash commands that mention crates/jg-tunnel/src/store.rs plus tunnel paths can trip the credential-store guard
about:
- crates/jg-tunnel/src/store.rs
links: []
supersedes: []
by:
  agent: a76
  task: tunnel-restart-port
  branch: master
created: 2026-12-31T01:38:10Z
---

A `sed -i ... crates/jg-tunnel/src/store.rs` whose replacement text mentioned the tunnel dir was denied as reading XDG_CONFIG_HOME/jonggrang/tunnel; use the Edit tool for store.rs.
