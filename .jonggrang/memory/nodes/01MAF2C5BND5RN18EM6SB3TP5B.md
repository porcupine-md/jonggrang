---
id: 01MAF2C5BND5RN18EM6SB3TP5B
kind: gotcha
title: Candi clipboard tests race PATH and the 2s owner bound
about:
- candi/src/platform/linux/clipboard_tests.rs
links: []
supersedes: []
by:
  agent: worker-2
  task: hide-release
  branch: master
created: 2026-12-22T14:27:05Z
---

The full candi suite has load-sensitive timing tests and PATH races; earlier gates only ran filtered tests. ForkingHelper scripts call cat/sleep/printf through PATH, which config env tests swap unless the test holds test_config_env_lock. The owner-survival assert must be elapsed < clipboard::TIMEOUT (5s), not 2s, because the owner sleeps 30s and the check is "did not wait for the owner", not wall-clock speed.
