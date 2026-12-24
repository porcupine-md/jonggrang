---
id: 01MAK2RVGKB74WHHJFF136525F
kind: convention
title: 'Integration install tests: pass the temp dir to install_X_in(dir), don''t rely on *_HOME twice'
about:
- candi/src/integration/tests.rs
- candi/src/integration/targets.rs
links: []
supersedes: []
by:
  agent: a11
  task: ci-qwen-test-isolation
  branch: master
created: 2026-12-24T03:50:59Z
---

install_qwen/uninstall_qwen are thin wrappers over install_qwen_in(&Path)/uninstall_qwen_in(&Path). The qwen tests pass the temp dir directly, so a second call can't fall back to the real ~/.qwen when the env var is lost (CI run 51499246865). Other agents still use the env-resolving pattern; if one flakes in CI with 'config directory not found at /home/runner/...', apply the same split. Only one test per agent should exercise the env resolution path.
