---
id: 01MAG52BD66S5MQJ8AHQAZNY4J
kind: convention
title: Use a manifest-status or ClipboardWrite AppEvent as a queue filler in tests
about:
- candi/src/app/**
- candi/src/server/headless/tests/**
- candi/src/pane.rs
links: []
supersedes: []
by:
  agent: a7
  task: candi-drop-update
  branch: master
created: 2026-12-23T00:33:24Z
---

Tests that fill the app event queue used AppEvent::UpdateReady (now removed). Use AgentDetectionManifestsUpdated with status.last_check_unix=N when you need observable state (see app/mod.rs manifest_status_event), or ClipboardWrite{content: vec![]} as an inert filler.
