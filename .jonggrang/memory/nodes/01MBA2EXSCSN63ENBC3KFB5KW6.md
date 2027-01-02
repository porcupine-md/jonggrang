---
id: 01MBA2EXSCSN63ENBC3KFB5KW6
kind: decision
title: 'Second views attach with --follow-size: they never take a tab''s geometry while a non-follow client views it'
about:
- candi/src/server/headless/**
- crates/jg-tunnel/src/daemon.rs
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: a119
  task: scroll-jump-on-prompt
  branch: master
created: 2027-01-02T02:08:05Z
---

candi moves a tab's size to the client that last typed, focused, resized or navigated (client_views.rs tab_geometry_controllers). Two clients of different sizes make panes flip sizes on every keypress, and every harness repaints (a visible jump). The follow_size hello flag (candi::set_follow_size, `jonggrang attach --follow-size`) is gated in claim_shell_tab_geometry, claim_unowned_shell_tab_geometry and reapply (follow_client_defers_geometry). The tunnel term_argv always passes it. New geometry-claim paths must go through these helpers.
