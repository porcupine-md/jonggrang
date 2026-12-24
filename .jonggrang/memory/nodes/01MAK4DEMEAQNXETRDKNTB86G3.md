---
id: 01MAK4DEMEAQNXETRDKNTB86G3
kind: module
title: attach session picker lives in crates/jg-cli/src/remote/picker.rs (decide/Picker/run)
about:
- crates/jg-cli/src/remote/**
- crates/jg-cli/src/runtime.rs
- crates/jg-cli/src/remote.rs
links: []
supersedes: []
by:
  agent: a11
  task: attach-session-picker-2
  branch: master
created: 2026-12-24T04:19:42Z
---

picker::decide(sessions, recorded, explicit, tty, run) is the single rule: --session or non-TTY -> Choice::Default (old behaviour), 0 sessions -> Default, 1 -> attach it directly, >1 -> run the picker. remote::pick_remote_session takes injected list/run closures (fake ssh runner in tests). It sits under remote/ only because main.rs (module list) was leased elsewhere.
