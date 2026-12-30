---
id: 01MB3D4P8RK6V0REVBRK6S7M7E
kind: gotcha
title: 'mDNS test skips on this dev host: multicast is dropped on physical NICs; run the test binary in docker to see it pass'
about:
- crates/jg-tunnel/**
links: []
supersedes: []
by:
  agent: a68
  task: tunnel-mdns
  branch: master
created: 2026-12-30T12:00:03Z
---

daemon::tests::a_paired_device_finds_the_host_by_id_alone_over_mdns probes IPv4 multicast first and skips when it fails. On the dev server only lo/tailscale loop multicast back. unshare -rn is not permitted. Run: docker run --rm -v <target/debug/build/jg-tunnel/*/out/jg_tunnel-*>:/t:ro archlinux:latest /t mdns --nocapture (needs dangerouslyDisableSandbox).
