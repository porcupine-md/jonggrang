---
id: 01MAPPV72MTFWMPK4JN6J4ZEZN
kind: convention
title: Messages that point the lead at text start with `[quote] from <source>`
about:
- crates/jg-cli/src/quote.rs
- crates/jg-view/src/review.rs
- crates/jg-cli/assets/skill/lead.md
links: []
supersedes: []
by:
  agent: a6
  task: quote-to-lead
  branch: master
created: 2026-12-25T13:39:31Z
---

`link quote` (pane selections) and the diff viewer's review comments share one shape: the first line names the source (agent with role and task, `<tab> pane <id>`, or `the diff of task tN: file:lines`), then a detail line, fenced text, then the comment. lead.md has one rule for both. New ways to point the lead at text should use the same shape.
