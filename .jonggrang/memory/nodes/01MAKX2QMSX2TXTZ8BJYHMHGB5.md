---
id: 01MAKX2QMSX2TXTZ8BJYHMHGB5
kind: fact
title: 'release.yml: vars.MACOS_SIGNING=off ships unsigned macOS binaries even with secrets set'
about:
- .github/workflows/release.yml
- docs/release.md
links: []
supersedes: []
by:
  agent: a11
  task: release-0-31-1b
  branch: master
created: 2026-12-24T11:30:46Z
---

Repo/org Actions variable (not a secret). Any other value or none keeps the old rules: 6 secrets sign or fail, 0 ships unsigned with a warning, a partial set fails. Docs: docs/release.md#turning-signing-off-macos_signing. 0.31.1 needs it set to off, because APPLE_CERTIFICATE_P12 is not valid base64.
