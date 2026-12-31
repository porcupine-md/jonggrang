---
id: 01MB5KFXG7HYZ3RJ1WC6ZNMKGS
kind: gotcha
title: Gate fixes apply only after every agent MCP/board restarts; old processes keep building junk
about:
- crates/jg-cli/src/restale.rs
- crates/jg-core/src/gate/**
links: []
supersedes: []
by:
  agent: a82
  task: target-growth-2
  branch: master
created: 2026-12-31T08:29:32Z
---

Check `readlink /proc/<pid>/exe` for '(deleted)' on jonggrang mcp/board processes whose cwd is the repo. A Dec-23 claude agent's MCP still ran an old binary on 2026-12-31. Leaked e2e boards are running from target/debug/.jg-e2e-bin-* (713 MB each).
