---
id: 01MAK2E312HMNA113GF7FFKESV
kind: gotcha
title: 'test-install.sh TTY checks: feed answers through script(1); the feeder can hit SIGPIPE under pipefail'
about:
- scripts/test-install.sh
- install.sh
links: []
supersedes: []
by:
  agent: a13
  task: installer-offers-onboard
  branch: master
created: 2026-12-24T03:45:06Z
---

on_tty pipes the answer into `script -qec cmd /dev/null` and returns ${PIPESTATUS[1]}. When the installer never reads, as with JONGGRANG_NO_ONBOARD=1, the printf into the closed pipe fails, and pipefail would otherwise fail the test. The fake release binary appends its args to $JG_FAKE_LOG so tests can tell whether onboard ran.
