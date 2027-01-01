---
id: 01MB8HN7653RQ06SHBNJSS7GDM
kind: decision
title: Rust SDK stdio transport is Conn::Stdio behind feature `stdio` (default, tokio/process); not in mobile/embedded sets
about:
- crates/jonggrang-sdk/**
links: []
supersedes: []
by:
  agent: a102
  task: t30
  branch: master
created: 2027-01-01T11:55:11Z
---

Operator::stdio(std::process::Command) / OperatorCommand spawn the operator child; StdioConn kills it on close and reports exit status + last 20 stderr lines as Error::Closed. Keep the feature out of `mobile` and `tls-rustcrypto` builds: tokio/process does not suit ESP-IDF or App Store apps.
