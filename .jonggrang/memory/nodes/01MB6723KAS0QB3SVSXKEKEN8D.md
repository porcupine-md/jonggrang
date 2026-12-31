---
id: 01MB6723KAS0QB3SVSXKEKEN8D
kind: gotcha
title: Bash guard blocks commands containing the push notification method name
about:
- crates/jg-mcp/src/tests_operator*.rs
links: []
supersedes: []
by:
  agent: a93
  task: t27
  branch: master
created: 2026-12-31T14:11:31Z
---

A heredoc or command whose text contains 'notifications/jonggrang/…' is denied as the bot's credential store path. Write such test code with the Edit/Write tools, and in code refer to operator_events::EVENTS_NOTIFICATION.
