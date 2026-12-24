---
id: 01MAF37M7T5YEHJ9TMRE7Q73EZ
kind: convention
title: Fake candi replies must use real candi shapes from jg_runtime::fixtures
about:
- crates/jg-cli/src/fakecandi.rs
- crates/jg-cli/tests/**
- crates/jg-runtime/src/**
links: []
supersedes: []
by:
  agent: worker-1
  task: t5
  branch: master
created: 2026-12-22T14:42:05Z
---

jg-runtime/src/fixtures/*.json are real captured replies (pane.move new_tab/tab, pane.split, tab.create, agent.rename ok/launch_pending/not_found), exposed as jg_runtime::fixtures consts. Build fake replies from them (crate::fakecandi::{pane_move,pane_split,tab_create}, or fixtures::value in tests/*.rs). Never hand-write shapes: a hand-written {"created_tab"} hid that candi nests it under move_result, and the unit tests passed while the real smoke test failed. To recapture: start `jonggrang runtime --session <scratch> server` and call the socket. .jonggrang/smoke.sh (lead-owned) is the e2e check against real candi.
