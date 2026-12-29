---
id: 01MAZTYEGZ2VWT4TPY1N89XBS2
kind: module
title: 'jonggrang-sdk transports: client::Conn (iroh|lite) + boxed AsyncRead/AsyncWrite streams'
about:
- crates/jonggrang-sdk/src/**
links: []
supersedes: []
by:
  agent: a55
  task: t18
  branch: master
created: 2026-12-29T02:44:21Z
---

Operator takes Conn + StreamRead/StreamWrite; Conn::error(fallback) maps the host's close (iroh close reason, or a lite close record / handshake Reply refusal) via classify_close. Lite: lite::dial spawns a pump owning socket+Transport, bridging to tokio duplex; lite has no half-close, so app shutdown sends a DONE close record.
