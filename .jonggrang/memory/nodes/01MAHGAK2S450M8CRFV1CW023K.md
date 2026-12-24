---
id: 01MAHGAK2S450M8CRFV1CW023K
kind: gotcha
title: A new candi detect::Agent variant also needs config/sound.rs, ALL/SCREEN_MANIFEST_AGENTS sizes and a bundled manifest
about:
- candi/src/detect/**
- candi/src/config/sound.rs
links: []
supersedes: []
by:
  agent: a7
  task: candi-crush-qoder
  branch: master
created: 2026-12-23T13:09:23Z
---

Agent::ALL and SCREEN_MANIFEST_AGENTS are fixed-size arrays; every SCREEN_MANIFEST_AGENTS entry needs a manifests/<label>.toml in BUNDLED_MANIFESTS (all_bundled_manifests_parse_and_validate), and config/sound.rs matches every variant. The executable test in detect/mod.rs lists every agent.
