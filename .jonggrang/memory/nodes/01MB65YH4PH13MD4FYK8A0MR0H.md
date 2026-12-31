---
id: 01MB65YH4PH13MD4FYK8A0MR0H
kind: gotcha
title: 'Fast fallback tests: an iroh ticket with no addresses fails the dial at once as Unreachable'
about:
- crates/jonggrang-sdk/tests/**
links: []
supersedes: []
by:
  agent: a92
  task: t26
  branch: master
created: 2026-12-31T13:52:05Z
---

tests/daemon.rs dead_ticket(): Ticket::new(EndpointAddr::new(id)) with relays, address lookup and mdns off (client.with_mdns(false)). A dead UDP address would instead wait for the 20s DIAL_TIMEOUT.
