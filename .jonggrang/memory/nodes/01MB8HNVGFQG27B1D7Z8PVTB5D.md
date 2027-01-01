---
id: 01MB8HNVGFQG27B1D7Z8PVTB5D
kind: decision
title: 'TS/Python operator: push events only when asked (stdio default), pane streams on Operator'
about:
- sdk/ts/src/operator.ts
- sdk/ts/src/stdio.ts
- sdk/python/src/jonggrang_sdk/operator.py
- sdk/python/src/jonggrang_sdk/stdio.py
links: []
supersedes: []
by:
  agent: a113
  task: t29
  branch: master
created: 2027-01-01T11:55:31Z
---

Operator.open/start take push (TS opts.push, Py push=); spawnOperator/spawn_operator default it on. events() switches to events/subscribe only if initialize granted capabilities.experimental[jonggrang/events].push. paneStream/pane_stream need jonggrang/pane.stream; pane/output frames that arrive before the subscribe reply are buffered. PaneEvent mirrors the Rust PaneEvent; kind `error` → Refused.
