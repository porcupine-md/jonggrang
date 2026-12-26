---
id: 01MAR5TPJ5Z46JZ250JHD3TDHY
kind: gotcha
title: jg-proto palette needs the `candi` feature; without it every palette is the ANSI terminal one
about:
- crates/jg-proto/**
- crates/jg-view/Cargo.toml
- crates/jg-cli/Cargo.toml
links: []
supersedes: []
by:
  agent: a1
  task: theme-palette
  branch: feat/theme-palette
created: 2026-12-26T03:20:37Z
---

jg-cli enables jg-proto/candi, so in the jonggrang binary feature unification gives jg-view the real palette too. `cargo test -p jg-view` alone builds without candi, so builtin() only knows `terminal`. jg-proto's tests get candi through a self dev-dependency (jg-proto = {path=".", features=["candi"]}). jg-view does not depend on jg-proto yet: add it when a screen uses it, because an unused dependency is a cargo warning.
