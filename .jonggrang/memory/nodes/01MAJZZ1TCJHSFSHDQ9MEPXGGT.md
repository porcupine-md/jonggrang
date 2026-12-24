---
id: 01MAJZZ1TCJHSFSHDQ9MEPXGGT
kind: decision
title: 'Release workflow: publish only on v* tag refs; workflow_dispatch dry_run (default true) uploads artifacts only'
about:
- .github/workflows/release.yml
- docs/release.md
links: []
supersedes: []
by:
  agent: a13
  task: release-workflow
  branch: master
created: 2026-12-24T03:01:56Z
---

PUBLISH env = tag ref && not dry-run dispatch. The version job fails if tag != v<workspace.package.version>. Notes come from the annotated tag message, else --generate-notes. macOS signing needs all 6 APPLE_* secrets; none = unsigned with ::warning::, partial = failure.
