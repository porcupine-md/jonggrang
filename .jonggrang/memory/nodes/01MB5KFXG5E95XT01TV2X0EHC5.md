---
id: 01MB5KFXG5E95XT01TV2X0EHC5
kind: gotcha
title: resolver.feature-unification is ignored on stable cargo 1.100 (needs -Zfeature-unification)
about:
- .cargo/config.toml
links: []
supersedes: []
by:
  agent: a82
  task: target-growth-2
  branch: master
created: 2026-12-31T08:29:32Z
---

So -p vs --workspace selections still build separate units for shared deps with different features. Don't add it to .cargo/config.toml: cargo warns and ignores it.
