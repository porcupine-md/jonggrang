---
id: 01MBA31W1VA25ZADRD7H47TM1W
kind: gotcha
title: 'candi API params ignore unknown keys: a misnamed target silently falls back to the focused pane'
about:
- candi/src/api/**
- candi/src/app/api/**
- crates/jg-mcp/src/operator_candi.rs
links: []
supersedes: []
by:
  agent: a120
  task: pane-split-unfocused-tab
  branch: master
created: 2027-01-02T02:18:26Z
---

candi's request structs don't deny unknown fields. pane.split's target is `target_pane_id` (now also accepts `pane_id`); any other misnamed id is dropped and the method acts on the focused pane/active workspace instead of erroring. When a raw candi call 'hits the wrong pane/tab', check the param names against candi/src/api/schema/*.rs first.
