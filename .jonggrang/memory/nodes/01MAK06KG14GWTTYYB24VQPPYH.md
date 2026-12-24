---
id: 01MAK06KG14GWTTYYB24VQPPYH
kind: convention
title: JONGGRANG_DOWNLOAD_BASE means the same in install.sh and `jonggrang update`
about:
- crates/jg-cli/src/update.rs
- install.sh
- scripts/test-install.sh
- docs/update.md
links: []
supersedes: []
by:
  agent: a12
  task: self-update
  branch: master
created: 2026-12-24T03:06:04Z
---

It replaces https://github.com/porcupine-md/jonggrang/releases with the same layout: <base>/latest/download/<asset> and <base>/download/vX.Y.Z/<asset>. With a mirror the GitHub API is skipped. An http mirror may redirect <base>/latest to …/tag/vX.Y.Z; otherwise update downloads the latest asset and reads its `--version`, so a fake binary must print `jonggrang X.Y.Z …`.
