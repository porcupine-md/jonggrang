---
id: 01MAKVMPPQ8WKW52DP2AEJ9RTF
kind: convention
title: TUIs read keys via crate::onboard::read_event(cmd), not crossterm event::read
about:
- crates/jg-cli/src/onboard/**
- crates/jg-cli/src/remote/picker.rs
- candi/Cargo.toml
links: []
supersedes: []
by:
  agent: a11
  task: macos-onboard-tty-2
  branch: master
created: 2026-12-24T11:05:37Z
---

It turns 'Failed to initialize input reader' into 'could not read the terminal (…); run `<cmd>` from your shell'. ratatui::restore runs after the loop, so the screen is restored. crossterm uses the use-dev-tty feature (candi/Cargo.toml) for macOS /dev/tty.
