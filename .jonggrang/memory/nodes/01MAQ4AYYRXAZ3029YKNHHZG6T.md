---
id: 01MAQ4AYYRXAZ3029YKNHHZG6T
kind: decision
title: Viewer Issues view gets data only via `jonggrang --json issues list|show|pickup|pr` in a thread
about:
- crates/jg-view/src/issues*.rs
- crates/jg-cli/src/issues.rs
- crates/jg-cli/src/issues/**
links: []
supersedes: []
by:
  agent: a11
  task: issues-tab
  branch: master
created: 2026-12-25T17:35:19Z
---

jg_view::issues holds the reply types (ListReply, ShowReply, ActionReply, Row, Detail) that jg-cli serializes; the viewer never runs gh/glab. Opts.jonggrang = the exe; None (tests) means no fetching, so set data with Issues::set_list / details directly and inject replies with Issues::inject.
