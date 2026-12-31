---
id: 01MB69S6DS9GX9QE9KXW00MNSG
kind: module
title: 'Push webhook: crates/jg-mcp/src/webhook.rs (operator.webhook), hooks in lib.rs, operator.rs, operator_events.rs'
about:
- crates/jg-mcp/src/webhook*.rs
- crates/jg-mcp/src/lib.rs
- crates/jg-mcp/src/operator*.rs
- crates/jg-cli/src/mcpspec.rs
- docs/notifications.md
links: []
supersedes: []
by:
  agent: a96
  task: push-webhook
  branch: master
created: 2026-12-31T14:59:04Z
---

webhook::current() is a process-global (install() from jg-cli main.rs for `jonggrang mcp`), with a thread-local override (set_override) for tests. The operator uses cfg.webhook instead. Add new needs-you events to webhook::EVENTS. The api.md Webhook table is generated from EVENTS in mcpspec.rs webhook_md, so add a row there too, then update docs/notifications.md#webhook.
