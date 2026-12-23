---
id: 01MAHFB07M7M24WAV0P1DSE4QB
kind: gotcha
title: omp extension = pi-extension.ts with text patches; edits to the Pi source must keep the spots
about:
- crates/jg-hook/assets/pi-extension.ts
- crates/jg-hook/src/harness/omp.rs
links: []
supersedes: []
by:
  agent: a6
  task: harness-adapters-a
  branch: master
created: 2026-12-23T12:52:08Z
---

omp_extension_source replaces the header line, ["hook", event, "--agent", "pi"], the before_agent_start messageType check, and the whole block from `  pi.on("agent_before_settle"` up to `  // ── tools:`, swapping in omp's session_stop handler. If one of these is gone, launch fails with Error::Invalid, and adapters_a::omp_extension_is_the_pi_extension_adapted catches it.
