---
id: 01MB8JCKVQJ4DDY99M9KP0Y4K7
kind: gotcha
title: 'Release bump: esp32-iroh lock has esp-idf-svc 0.51.x and candi/Cargo.lock has wit-bindgen 0.51.0, not ours'
about:
- CHANGELOG.md
- Cargo.lock
- sdk/**
- candi/Cargo.lock
links: []
supersedes: []
by:
  agent: a108
  task: release-0-52-0-5
  branch: master
created: 2027-01-01T12:07:58Z
---

When bumping versions with sed, change only our crates' entries (name-anchored): sdk/esp32-iroh/Cargo.lock has 6 of ours (esp32-iroh, jg-hook, jg-proto, jg-tunnel, jonggrang-sdk, jonggrang-sdk-core); candi/Cargo.lock needs no change. The workspace bump touches 11 files; the Python version lives in sdk/python/src/jonggrang_sdk/operator.py, not __init__.py.
