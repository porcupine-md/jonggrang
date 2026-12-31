---
id: 01MB5YTYG1ASMG75T6BQTDVD1E
kind: fact
title: pane_keys names come from candi parse_key_combo; there is no home/end/pageup/delete key
about:
- crates/jg-mcp/src/operator_candi.rs
- candi/src/config/keybinds.rs
links: []
supersedes: []
by:
  agent: a89
  task: t22
  branch: master
created: 2026-12-31T11:47:47Z
---

candi pane.send_keys -> api_helpers::parse_api_key -> config::keybinds::parse_key_combo. The operator mirrors that list in operator_candi.rs PANE_KEYS / PANE_KEY_MODIFIERS (spec `key_names` on pane_keys). Update both together if candi gains keys.
