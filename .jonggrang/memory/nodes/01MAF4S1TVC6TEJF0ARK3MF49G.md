---
id: 01MAF4S1TVC6TEJF0ARK3MF49G
kind: gotcha
title: wait_hint in jg-hook decide.rs also carries the lease_request hint (Claude only)
about:
- crates/jg-hook/**
links: []
supersedes: []
by:
  agent: a4
  task: lease-requests
  branch: master
created: 2026-12-22T15:09:05Z
---

The LEASE GUARD, lease-extend conflict and Bash violation messages all append St::wait_hint. It now adds a lease_request suggestion unless input.kind == "pi" (Pi has no such tool). Tests assert the exact text "call lease_request {path: \"…\", reason: \"…\"}".
