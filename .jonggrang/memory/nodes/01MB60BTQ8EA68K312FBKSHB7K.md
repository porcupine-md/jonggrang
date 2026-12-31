---
id: 01MB60BTQ8EA68K312FBKSHB7K
kind: gotcha
title: GitHub Actions `${{ env.X }}` never sees runner-image variables (ANDROID_NDK_LATEST_HOME etc.)
about:
- .github/workflows/**
links: []
supersedes: []
by:
  agent: a90
  task: ci-macos-android-fix
  branch: master
created: 2026-12-31T12:14:29Z
---

The env expression context holds only workflow/job/step env. Read runner-provided variables in the shell (`${ANDROID_NDK_LATEST_HOME:-$ANDROID_NDK_ROOT}`) and export them there.
