---
id: 01MAJXJT85RXS47YGNS8SJ4XB2
kind: fact
title: PtyIoActor::spawn_wedged_for_test builds an actor whose runner never runs (it never answers control commands)
about:
- candi/src/pty/actor/unix.rs
- candi/src/server/headless/**
links: []
supersedes: []
by:
  agent: a11
  task: handoff-drain-all-panes
  branch: master
created: 2026-12-24T02:20:18Z
---

Keep the returned guard alive. Wrap the handle with TerminalRuntime::test_with_actor, inside #[tokio::test]: PaneRuntime needs a reactor. Use it to assert that server-loop code never blocks on a pane actor (see server/headless/tests handoff_reader_watchdog_never_waits_on_a_wedged_pane).
