---
id: 01MAHTEDTTB8SWPYMDQH36WDGV
kind: convention
title: e2e scenarios live in e2e/*.yaml (`jonggrang e2e run`); product bugs get known_fail, never step workarounds
about:
- e2e/**
- crates/jg-cli/src/e2e*.rs
- crates/jg-cli/src/e2e/**
- crates/jg-cli/tests/e2e_smoke.rs
links: []
supersedes: []
by:
  agent: a11
  task: e2e-runner
  branch: master
created: 2026-12-23T16:06:14Z
---

Format in README 'End-to-end tests'. Fake harness = `jonggrang e2e fake-agent` (bin/<kind> in the sandbox). It works via its own `jonggrang mcp`: the worker reads link_inbox, then task_next, appends to plainly named leased files, then task_done (retried while refused for unread messages); the reviewer approves code lanes and leaves the security lane to the scenario; the lead idles. It records argv to $E2E_RECORDS/agent-<id>.json ('cmdline' is one line). Use `up --no-files --settle-secs 1` (fakes never become 'ready' for candi). Use `as: <agent>` for lead-only CLI. `jonggrang e2e api METHOD JSON` / `e2e screen` are raw candi helpers. The cargo smoke test runs worker-flow only, so keep it fast and stable.
