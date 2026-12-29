---
id: 01MB0GRDBV47VQEPTBBW8KPXJ3
kind: fact
title: 'jonggrang-sdk tests/common: spec-driven stand-in operator for the real tunnel daemon'
about:
- crates/jonggrang-sdk/tests/**
links: []
supersedes: []
by:
  agent: a61
  task: sdk-full-api
  branch: master
created: 2026-12-29T09:05:32Z
---

spec_host(lite) starts jg-tunnel with a python operator that reads docs/api/jonggrang-api.json: lists/refuses per mode with the spec's error texts, denies control-mode confirm:always tools ('nobody attached'), returns spec examples, logs every call's args (SpecHost::last). Used by api_host.rs (Rust, iroh) and c_api.rs (C jg-posix tour over lite; make -C sdk/c test runs it).
