---
id: 01MAZMF6HYB242W9B6MWPDZ7J0
kind: decision
title: 'Tunnel ssh config: jonggrang owns ~/.ssh/jonggrang.conf; ~/.ssh/config only gets one Include line'
about:
- crates/jg-cli/src/tunnel/**
- crates/jg-cli/src/tunnel.rs
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-ssh
  branch: master
created: 2026-12-29T00:51:10Z
---

crates/jg-cli/src/tunnel/ssh_config.rs rewrites the owned file whole (one Host block per machine, upsert by name) and adds `Include jonggrang.conf` at the top of the user's config only after a yes on a terminal; writes go through canonicalize so a symlinked config stays a symlink. Relative Include paths resolve under ~/.ssh even when candi's managed -F config includes ~/.ssh/config.
