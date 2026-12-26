---
id: 01MAS2MPMV6M5G3BEJXECWWQN0
kind: fact
title: Planned docs/sessions.md text for the picker (for picker-up)
about:
- docs/sessions.md
links: []
supersedes: []
by:
  agent: a37
  task: project-picker
  branch: master
created: 2026-12-26T11:44:09Z
---

Add after '## Recent projects': '## Open a project from candi' — ctrl+b N, the sidebar + and the phone '+ new workspace' open the Open project picker: Recent lists `jonggrang projects` (newest first; running / running in session X), type to filter, ↵ opens; Browse folder… (starts at home, tab completes, ↑↓ pick, ↵ opens); New project… (name + folder, default the most recent project's parent, creates it and runs git init); Empty shell (old behaviour). esc cancels. Without jonggrang there is no Recent. `[ui] new_workspace_picker = false` restores the old new workspace. Link docs/keybindings.md#new-workspace-open-project and describe what opening does once picker-up starts the team.
