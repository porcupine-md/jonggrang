---
id: 01MAPHH7YNS6S4G0RH66QFVRW1
kind: decision
title: 'Managed git/search secret checks: ask git with --name-only, and deny with an exclude hint'
about:
- crates/jg-hook/src/security.rs
- crates/jg-hook/tests/redteam.rs
links: []
supersedes: []
by:
  agent: a11
  task: security-redteam-e2e
  branch: master
created: 2026-12-25T12:06:41Z
---

check_git_dump runs `git <diff|show|log> <opts> --name-only --format= -- <specs>` (3 s limit, else falls back to secrets in the index) and denies when a secret file would print. grep/archive use index secrets plus pathspecs. check_search_command/check_search_tool deny grep -r/rg/ag/Grep over trees holding secret files unless --exclude / -g '!' globs or a narrower path leave them out. Exclude pathspecs (':!.env') are not treated as reads.
