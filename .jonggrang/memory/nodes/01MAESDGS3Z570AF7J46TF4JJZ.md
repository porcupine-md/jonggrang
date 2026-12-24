---
id: 01MAESDGS3Z570AF7J46TF4JJZ
kind: decision
title: Native read-only viewer replaced the druk fork
about:
- crates/jg-view/**
- crates/jg-cli/src/files.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

jonggrang files / jonggrang git are our own ratatui viewer (crates/jg-view): tree with git marks, syntect highlighting, pulldown-cmark markdown, diffs, and a lazygit-style Git view with hunk/line staging. Files stay read-only by design. The relief (druk) fork was deleted; don't reintroduce a Bun/TS dependency.
