---
id: 01MAS8G5N60ZK70JMW1SCXXKH9
kind: convention
title: 'Picker rows: status is fitted first, the path gets the remaining width'
about:
- candi/src/client/shell/overlays.rs
- candi/src/client/shell/project_picker.rs
links: []
supersedes: []
by:
  agent: a36
  task: picker-path-truncate
  branch: master
created: 2026-12-26T13:26:32Z
---

overlays.rs render_project_picker asks RecentProject::status_fitted(budget) where budget = inner width - indent(2) - min(path width,16) - gap; the status may shorten to 'running: <cut session>' or 'running' but is never dropped. Paths go through project_picker::truncate_path (component-wise middle cut, unicode-width aware), not sessions::truncate_middle.
