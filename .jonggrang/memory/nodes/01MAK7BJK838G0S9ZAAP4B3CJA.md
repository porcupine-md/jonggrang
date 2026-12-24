---
id: 01MAK7BJK838G0S9ZAAP4B3CJA
kind: convention
title: 'Space-menu team actions: JonggrangConfirm preview → confirm; `now` adds an n button'
about:
- candi/src/client/shell/jonggrang.rs
- candi/src/client/shell/context_menu.rs
- candi/src/client/shell/overlays.rs
- candi/src/client/shell/mouse.rs
- candi/src/api/schema/jonggrang.rs
links: []
supersedes: []
by:
  agent: a12
  task: t14
  branch: master
created: 2026-12-24T05:11:07Z
---

Add a constructor on JonggrangConfirm (jonggrang.rs), an allowlist entry for `--json <args> --dry-run` and the run args, and a context_menu item. Set `now: Some(args)` for a second confirm; preview_finished drops it when the plan's `later` is empty and appends APPLY_NOW_WARNING. The button's hit target is OverlayRender.clear (mouse.rs).
