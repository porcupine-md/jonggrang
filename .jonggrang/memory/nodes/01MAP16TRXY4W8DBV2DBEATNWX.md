---
id: 01MAP16TRXY4W8DBV2DBEATNWX
kind: decision
title: update channel lives in $XDG_CONFIG_HOME/jonggrang/update-channel, not jonggrang.yaml
about:
- crates/jg-cli/src/update.rs
- crates/jg-cli/src/update/**
- docs/update.md
links: []
supersedes: []
by:
  agent: a12
  task: update-rollback-channel
  branch: master
created: 2026-12-25T07:21:23Z
---

One line, 'stable' or 'beta'. Written only when --channel is given without --check. Beta finds its target with newest_release() over the GitHub releases list (JONGGRANG_RELEASES_URL overrides it; tests use a file:// releases.json) and downloads <base>/download/<tag>. Ctx has releases_url and channel_file, so tests never touch the real config.
