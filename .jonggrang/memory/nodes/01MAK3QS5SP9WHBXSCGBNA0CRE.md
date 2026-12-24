---
id: 01MAK3QS5SP9WHBXSCGBNA0CRE
kind: module
title: 'onboard::up owns `jonggrang up`''s entry: wizard decision, writes, then orchestrate::up'
about:
- crates/jg-cli/src/onboard/up.rs
- crates/jg-cli/src/main.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a12
  task: up-wizard-2
  branch: master
created: 2026-12-24T04:07:52Z
---

main.rs Cmd::Up → onboard::up::up(root, UpArgs, json). wants_wizard(interactive, args, has_project_file, chose_default) is the single rule; non-TTY/--default/--no-interactive/--dry-run fall back to setup::auto_init_with(root, agents, true) + team flags written via wizard::from_flags. clone.rs (branch) still calls orchestrate::up directly, without the wizard.
