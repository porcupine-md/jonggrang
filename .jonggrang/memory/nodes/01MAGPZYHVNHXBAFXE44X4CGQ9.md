---
id: 01MAGPZYHVNHXBAFXE44X4CGQ9
kind: decision
title: jonggrang pane caller = nearest ancestor with JG_AGENT+matching JG_ROOT, then own env, cross-checked with CANDI_PANE_ID
about:
- crates/jg-cli/src/pane.rs
links: []
supersedes: []
by:
  agent: a11
  task: pane-guard-holes
  branch: master
created: 2026-12-23T05:46:40Z
---

pane.rs Caller::from_env reads the environ of ancestor processes from /proc (Linux) and trusts the first one whose JG_ROOT canonicalises to the project root. Ancestors of other projects are skipped so tests that agents run on temp projects still work. Caller::resolve(p, agent, pane) is the pure core: a pane of a live agent gives that agent, the lead's pane gives the lead, and no agent pane gives the human. JG_AGENT naming X inside Y's pane is refused. Test via resolve(), not via env vars.
