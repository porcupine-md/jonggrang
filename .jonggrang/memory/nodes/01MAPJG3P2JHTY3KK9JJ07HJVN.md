---
id: 01MAPJG3P2JHTY3KK9JJ07HJVN
kind: convention
title: docs/security.md is the user-facing summary of threat-model.md; keep them in step
about:
- docs/security.md
- docs/threat-model.md
- docs/guards.md
links: []
supersedes: []
by:
  agent: a12
  task: security-docs-web
  branch: master
created: 2026-12-25T12:23:33Z
---

security.md lists what agents cannot do, a red-team summary and the open gaps from threat-model.md (Not enforced lines, red-team open routes). When a guard or gap changes, update both. It must not call jonggrang a sandbox or say 'zero trust'.
