---
id: 01MAHFMYXFNDED2AMCKKD0KQVX
kind: gotcha
title: 'candi cannot start crush and runs only `qodercli`: jonggrang kinds must also exist in candi''s detect::lookup_agent'
about:
- crates/jg-hook/src/harness/**
- candi/src/detect/**
- crates/jg-cli/tests/e2e_harness*.rs
links: []
supersedes: []
by:
  agent: a11
  task: harness-docs-e2e-2
  branch: master
created: 2026-12-23T12:57:34Z
---

candi's agent.start maps the kind through detect::parse_agent_label and execs interactive_agent_executable(kind). crush has no Agent variant (UnsupportedKind, no status manifest). Qodercli execs `qodercli` though Qoder's docs name the binary `qoder`. A new jonggrang harness needs a candi Agent entry (exec name + detect manifest) before it can run in a pane; jonggrang's own tests use a fake candi and won't catch it.
