---
id: 01MB65JJV20NY41XFJMHWHXYQ8
kind: gotcha
title: New lite stream kinds in the spec must be added to TS proto.ts and Python protocol.py too
about:
- sdk/ts/src/proto.ts
- sdk/python/src/jonggrang_sdk/protocol.py
- docs/api/jonggrang-api.json
links: []
supersedes: []
by:
  agent: a90
  task: t25
  branch: master
created: 2026-12-31T13:45:33Z
---

SDK unit tests compare LITE kinds with spec lite.kinds. t24 added pane/term without updating the SDKs, which broke `npm test` and pytest on HEAD. Fixed in t25 (ALPN.pane, ALPN_PANE).
