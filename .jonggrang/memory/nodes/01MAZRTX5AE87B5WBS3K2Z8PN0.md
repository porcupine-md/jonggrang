---
id: 01MAZRTX5AE87B5WBS3K2Z8PN0
kind: decision
title: Protocol types live in jonggrang-sdk-core (no_std); jg-tunnel and jonggrang-sdk re-export them
about:
- crates/jonggrang-sdk-core/**
- crates/jg-tunnel/src/**
- crates/jonggrang-sdk/src/**
links: []
supersedes: []
by:
  agent: a56
  task: sdk-core
  branch: master
created: 2026-12-29T02:07:28Z
---

StreamKind, STREAM_HEADER, close codes, frame tags/MAX_FRAME/resize, Mode, PairRequest/PairReply, TermRequest (SDK alias TermOptions), MCP_VERSIONS and rpc types are defined once in crates/jonggrang-sdk-core. Change them there; keep the crate no_std (CI builds it for thumbv7em-none-eabihf; deps must use default-features = false). Host policy (check_kind, ExecRequest, CandiRequest) stays in jg-tunnel.
