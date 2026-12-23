---
id: 01MAGKVQR5ATPK079K0B642A2V
kind: gotcha
title: While compact is on, the board's origin tab has live layout '<preset> none'; don't clear layout.live.* then
about:
- crates/jg-cli/src/relayout.rs
- crates/jg-cli/src/compact.rs
links: []
supersedes: []
by:
  agent: a11
  task: compact-cli
  branch: master
created: 2026-12-23T04:51:56Z
---

compact on sets layout.live.<tab> to '<preset> none' so relayouts keep the board in its own `board` tab. compact.state stores the previous value (prev_live), and `off` restores it or deletes the key. Anything that rewrites layout.live.<tab> during compact (e.g. `jonggrang layout`) gets overwritten when compact is switched off.
