---
id: 01MB80CAEN2KH962SPDWKR03QS
kind: gotcha
title: 'Cross-project e2e: unset JG_ROOT for commands in the second project; a live lead''s inbox is emptied by the board'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a102
  task: desktop-p0-e2e
  branch: master
created: 2027-01-01T06:53:14Z
---

e2e steps set JG_ROOT to the sandbox repo, so `up` or `link` in another dir refuses ('$JG_ROOT is … but the current directory belongs to …'). A running agent's link messages are typed into its pane by the board, so `link inbox` shows 'inbox empty': check the pane instead. Pushed/operator JSON has sorted keys (data.state comes before kind).
