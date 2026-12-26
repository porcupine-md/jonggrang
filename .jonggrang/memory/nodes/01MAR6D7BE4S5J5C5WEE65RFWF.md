---
id: 01MAR6D7BE4S5J5C5WEE65RFWF
kind: fact
title: 'Phone sizes: <=64 cols candi uses its mobile single-column layout and never auto-compacts; 100x24 auto-compacts'
about:
- candi/src/client/shell/mobile.rs
- crates/jg-cli/src/compact.rs
- docs/phone.md
links: []
supersedes: []
by:
  agent: a24
  task: phone-compact
  branch: master
created: 2026-12-26T03:30:44Z
---

Mobile layout: 2-line header (`tab X · n/m`, `switch`), ctrl+b w switcher (agents, tabs, detach), no sidebar so ctrl+b b is a no-op. Auto compact only kicks in below 140x35 in the normal layout. docs/phone.md tells phone users to run `jonggrang compact on`.
