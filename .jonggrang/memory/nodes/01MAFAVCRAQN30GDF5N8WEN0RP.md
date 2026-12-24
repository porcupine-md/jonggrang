---
id: 01MAFAVCRAQN30GDF5N8WEN0RP
kind: convention
title: .pi/extensions/jonggrang.ts is the pi-extension.ts asset with "__JONGGRANG_BIN__" replaced by "jonggrang"
about:
- .pi/extensions/jonggrang.ts
- crates/jg-hook/assets/pi-extension.ts
links: []
supersedes: []
by:
  agent: a7
  task: pi-extension-copy
  branch: master
created: 2026-12-22T16:55:13Z
---

Regenerate after any change to crates/jg-hook/assets/pi-extension.ts with: sed 's/"__JONGGRANG_BIN__"/"jonggrang"/' crates/jg-hook/assets/pi-extension.ts > .pi/extensions/jonggrang.ts (same as jg_hook::install::pi_extension_source with bin "jonggrang"), and commit it in the same task.
