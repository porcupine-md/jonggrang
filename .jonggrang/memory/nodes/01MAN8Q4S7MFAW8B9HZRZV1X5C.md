---
id: 01MAN8Q4S7MFAW8B9HZRZV1X5C
kind: gotcha
title: Job-level `if:` cannot read workflow `env`, so the homebrew job repeats the PUBLISH expression
about:
- .github/workflows/release.yml
links: []
supersedes: []
by:
  agent: a11
  task: homebrew-tap
  branch: master
created: 2026-12-25T00:13:23Z
---

release.yml's PUBLISH env is not available in jobs.<id>.if. The homebrew job copies the tag/dry_run condition inline. Change both if publish rules change.
