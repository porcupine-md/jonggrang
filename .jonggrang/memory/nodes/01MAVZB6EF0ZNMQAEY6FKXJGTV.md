---
id: 01MAVZB6EF0ZNMQAEY6FKXJGTV
kind: gotcha
title: Don't run `cargo fmt --all` while other agents have WIP crates
about:
- crates/**
- candi/**
links: []
supersedes: []
by:
  agent: a47
  task: machine-json
  branch: master
created: 2026-12-27T14:44:15Z
---

It aborts on another task's half-written module (missing mod file) and may reformat files you don't lease. Format only your own files: `rustfmt --check --edition 2021 <file>` for workspace crates, `cd candi && cargo fmt` for candi.
