---
id: 01MB66YEX85ZMAJA6159EZ58YP
kind: convention
title: 'SDK EventStream cursor advances only at page ends; reset is a synthetic {kind: reset, cursor} event'
about:
- crates/jonggrang-sdk/src/operator.rs
links: []
supersedes: []
by:
  agent: a94
  task: t28
  branch: master
created: 2026-12-31T14:09:31Z
---

operator.rs sends Item::Event(v, Some(cursor)) only for a page's last event (Item::Cursor for empty pages), so EventStream::cursor() never skips unread events. A server reset yields {"kind":"reset","cursor":c} first, the same shape the TS/Python SDKs use. Keep both when changing the push or poll loops.
