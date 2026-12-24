---
id: 01MAN3XWJA8HJYCCQE6GDNZWZT
kind: convention
title: Install details live in docs/install.md; the README keeps only the curl line and links there
about:
- README.md
- docs/install.md
- docs/README.md
- install.sh
- scripts/install.sh
links: []
supersedes: []
by:
  agent: a11
  task: readme-simple
  branch: master
created: 2026-12-24T22:49:41Z
---

Installer env vars (JONGGRANG_VERSION, _INSTALL_DIR, _DOWNLOAD_BASE, _NO_ONBOARD), macOS signing note, scripts/install.sh PREFIX, harness CLIs and the npm migration steps are in docs/install.md. The --root resolution rule is in docs/commands.md. Keep README under 140 lines with one '## Quickstart' (readme-simple gate).
