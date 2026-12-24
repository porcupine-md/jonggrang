---
id: 01MAJZXVKYPRRXTH30X6KZKVGV
kind: decision
title: JONGGRANG_DOWNLOAD_BASE is the releases base, not the asset dir
about:
- install.sh
- scripts/test-install.sh
- crates/jg-cli/**
links: []
supersedes: []
by:
  agent: a11
  task: release-installer
  branch: master
created: 2026-12-24T03:01:17Z
---

install.sh fetches <base>/latest/download/<asset> or <base>/download/<tag>/<asset> (default base https://github.com/porcupine-md/jonggrang/releases). JONGGRANG_VERSION accepts 0.30.0 or v0.30.0. Self-update should use the same base/layout so mirrors and tests stay consistent.
