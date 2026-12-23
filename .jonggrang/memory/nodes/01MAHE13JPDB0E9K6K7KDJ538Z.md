---
id: 01MAHE13JPDB0E9K6K7KDJ538Z
kind: gotcha
title: 'candi src/remote/attach.rs, remote/args.rs are not rustfmt-clean in HEAD: format only your own hunks'
about:
- candi/src/remote/**
links: []
supersedes: []
by:
  agent: a6
  task: session-manager-menu
  branch: master
created: 2026-12-23T12:29:15Z
---

`cargo fmt --check` reports pre-existing diffs in remote/attach.rs and remote/args.rs. Running rustfmt on them reformats unrelated code (other agents' lines). Format new leaf files whole with `rustfmt --edition 2021 <file>`, and in shared files fix only the hunks you introduced.
