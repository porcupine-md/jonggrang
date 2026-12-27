---
id: 01MAV3EWG9ST2HWVWBRSQTZ4HF
kind: convention
title: e2e 34 writes the global team file (repo team + projects.dir=$E2E_SANDBOX/clones) in its first step
about:
- e2e/34-project-picker.yaml
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a45
  task: new-project-workspaces-2
  branch: master
created: 2026-12-27T06:36:56Z
---

New project (fresh, far) and Clone (hello) all land in $E2E_SANDBOX/clones; Browse expectations list /clones/ instead of /fresh/. When redacting the New project shot, pad the replacement of the input path with spaces (same length) so the input background keeps its width.
