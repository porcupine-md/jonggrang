---
id: 01MAZTJ463XT2T7SPF5FYXG4KR
kind: gotcha
title: Agents cannot run `jonggrang tunnel up/pair`; test lite clients against an in-process jg_tunnel Daemon
about:
- crates/jg-cli/tests/**
- sdk/**
links: []
supersedes: []
by:
  agent: a56
  task: sdk-c
  branch: master
created: 2026-12-29T02:37:37Z
---

The CLI refuses tunnel up/pair for agents (and gates run as agents). crates/jg-cli/tests/sdk_c.rs starts Daemon with cfg.lite=127.0.0.1:0, approves via offer_pair, revokes via Devices remove+save+d.reload(); jg_tunnel re-exports tokio so jg-cli needs no new deps.
