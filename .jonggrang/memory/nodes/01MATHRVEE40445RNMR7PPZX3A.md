---
id: 01MATHRVEE40445RNMR7PPZX3A
kind: fact
title: 'jonggrang.dev hero card is hero-term.js: animated onboard/up/attach with real CLI strings'
about:
- .jonggrang/site/**
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a42
  task: site-hero-term
  branch: master
created: 2026-12-27T01:27:48Z
---

index.html #hero-term holds the static no-JS/reduced-motion view; hero-term.js (deferred) builds the loop as a pausable action queue (phase() marks step starts for the onboard/up/attach buttons). Its lines mirror orchestrate.rs `up` output (▶ name kind in pane w1:pN, ✔ name idle kickoff sent, ✔ workspace w1 (jonggrang:my-app)) and onboard's `wrote <path>`: update them when that output changes.
