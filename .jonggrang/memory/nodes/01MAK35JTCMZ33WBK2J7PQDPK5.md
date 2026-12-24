---
id: 01MAK35JTCMZ33WBK2J7PQDPK5
kind: decision
title: '`setup` is a clap alias of `onboard`; non-TTY/--yes/--print/--json go to globalsetup::run'
about:
- crates/jg-cli/src/main.rs
- crates/jg-cli/src/onboard/mod.rs
- crates/jg-cli/src/globalsetup.rs
links: []
supersedes: []
by:
  agent: a12
  task: onboard-tui
  branch: master
created: 2026-12-24T03:57:56Z
---

Cmd::Setup is gone; Cmd::Onboard(OnboardArgs{check, #[flatten] WizardArgs}) has alias = "setup", so every setup flag still works. On a TTY the same flags pre-fill the TUI.
