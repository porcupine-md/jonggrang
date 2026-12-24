---
id: 01MAK0XG74HCWC7K017WPWGVT5
kind: gotcha
title: 'Release gate greps release.yml for retired runner names: keep them out of comments too'
about:
- .github/workflows/release.yml
- docs/release.md
links: []
supersedes: []
by:
  agent: a11
  task: release-macos-runner
  branch: master
created: 2026-12-24T03:18:34Z
---

The release-macos-runner gate fails on any 'macos-14' in release.yml, comments included. Put the history of retired images in docs/release.md. macOS runners are now macos-15 (arm64) and macos-15-intel (x86_64). MACOSX_DEPLOYMENT_TARGET=11.0 sets the minimum macOS, whichever runner builds it.
