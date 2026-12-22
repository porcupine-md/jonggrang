---
id: 01MAF91BKNC04X2KAA6C3JJ5H8
kind: convention
title: Inline shell tests can reuse super::super::tests::snapshot()
about:
- candi/src/client/shell/**
links: []
supersedes: []
by:
  agent: a7
  task: t10
  branch: master
created: 2026-12-22T16:23:31Z
---

shell/tests/mod.rs exports pub(super) snapshot(), visible from any shell submodule's #[cfg(test)] mod; build state with ClientShellState::new(ClientShellConfig::from_config(&Config::default())) + set_snapshot. Without a pane surface, pane_menu_origin falls back to (1,1).
