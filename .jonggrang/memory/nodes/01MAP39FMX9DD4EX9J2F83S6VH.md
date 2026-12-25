---
id: 01MAP39FMX9DD4EX9J2F83S6VH
kind: fact
title: jonggrang update --channel is saved in $XDG_CONFIG_HOME/jonggrang/update-channel; tests must set Ctx.channel_file
about:
- crates/jg-cli/src/update.rs
- crates/jg-cli/src/update/**
- docs/update.md
links: []
supersedes: []
by:
  agent: a13
  task: update-rollback-channel
  branch: master
created: 2026-12-25T07:57:47Z
---

run_with reads Ctx.channel_file and Ctx.releases_url (JONGGRANG_RELEASES_URL overrides the beta list). Tests point both into a temp dir, otherwise they read or write the real user config. --check does not save the channel.
