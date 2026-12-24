---
id: 01MAHM50YNRFJ23SDA11QK0VZQ
kind: decision
title: candi attach upgrades an older session server in place via live handoff (server/upgrade.rs)
about:
- candi/src/server/upgrade.rs
- candi/src/server/autodetect.rs
- candi/src/remote/attach.rs
- candi/src/api/schema/server.rs
links: []
supersedes: []
by:
  agent: a12
  task: session-auto-upgrade
  branch: master
created: 2026-12-23T14:16:15Z
---

ServerCapabilities.build {fingerprint, exe_mtime_ms} is taken once at server start (own_build reads /proc/self/exe on Linux, so it stays right after a reinstall). upgrade::plan orders by release number, then by exe mtime; a missing build means older. upgrade::run sends server.live_handoff{import_exe: opening binary}; a failed handoff is rolled back by the old server, so the attach goes on against it with guidance. Opt-outs: [session] auto_upgrade=false, --no-upgrade (stripped in lib.rs strip_no_upgrade), CANDI_NO_UPGRADE=1.
