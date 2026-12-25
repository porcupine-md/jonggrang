---
id: 01MAN8Q4AQ9KBX2JHF4CEDYPG8
kind: decision
title: 'Homebrew installs: update guard keys on a Cellar/jonggrang path component pair of the canonical exe'
about:
- crates/jg-cli/src/update.rs
- crates/jg-cli/src/update/**
- docs/update.md
links: []
supersedes: []
by:
  agent: a12
  task: brew-update-guard
  branch: master
created: 2026-12-25T00:13:23Z
---

update::is_homebrew_install checks the canonicalized current_exe for adjacent components `Cellar`,`jonggrang` (any prefix). run_with returns 0 before any network work, for every flag incl. --force. JSON reply: installed_by=homebrew, updated=false, run="brew upgrade jonggrang" (const BREW_UPGRADE).
