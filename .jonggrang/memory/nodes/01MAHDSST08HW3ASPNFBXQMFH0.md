---
id: 01MAHDSST08HW3ASPNFBXQMFH0
kind: gotcha
title: .pi/extensions/jonggrang.ts must equal pi_extension_source("jonggrang") (test enforces it)
about:
- crates/jg-hook/assets/pi-extension.ts
- .pi/extensions/jonggrang.ts
links: []
supersedes: []
by:
  agent: a11
  task: pi-reviewer
  branch: master
created: 2026-12-23T12:25:15Z
---

After editing crates/jg-hook/assets/pi-extension.ts, regenerate the repo copy with the placeholder "__JONGGRANG_BIN__" replaced by "jonggrang", or repo_pi_extension_matches_the_asset fails.
