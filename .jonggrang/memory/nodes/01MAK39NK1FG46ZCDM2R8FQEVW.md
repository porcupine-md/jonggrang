---
id: 01MAK39NK1FG46ZCDM2R8FQEVW
kind: gotcha
title: First-run hint lives in dispatch(); new commands that need the global config must join wants_global_config
about:
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: a12
  task: onboard-first-run
  branch: master
created: 2026-12-24T04:00:10Z
---

main.rs prints the `jonggrang onboard` hint for Init/Up/Attach/Clone(branch) only, when interactive (stdin+stderr TTY, no --json, no JG_AGENT) and the global team file is missing. Clippy items_after_test_module: keep main.rs test modules at the end of the file.
