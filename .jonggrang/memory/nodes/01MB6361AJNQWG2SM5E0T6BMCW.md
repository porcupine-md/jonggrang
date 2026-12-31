---
id: 01MB6361AJNQWG2SM5E0T6BMCW
kind: gotcha
title: 'Lite has no half-close: ending a stream''s input ends the whole lite connection'
about:
- crates/jonggrang-sdk/src/terminal.rs
- crates/jonggrang-sdk/src/lite.rs
- crates/jg-tunnel/src/lite.rs
links: []
supersedes: []
by:
  agent: a88
  task: t24
  branch: master
created: 2026-12-31T13:03:45Z
---

Over lite the SDK pump turns the app's write shutdown into a close record and the host pump stops on it, so the handler sees EOF and nothing more is delivered. SDK TermWriter::detach over lite therefore gets no Exit event; iroh detach keeps finish()+stopped() via terminal::TermSend::Iroh. Tests that need the host's last frames must not shut the input first.
