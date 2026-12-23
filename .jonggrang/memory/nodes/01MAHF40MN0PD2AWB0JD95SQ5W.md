---
id: 01MAHF40MN0PD2AWB0JD95SQ5W
kind: gotcha
title: team::EXAMPLE is a Deref<str>/Display value, not a &str const; its harness line comes from KINDS
about:
- crates/jg-cli/src/team.rs
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a7
  task: team-wizard
  branch: master
created: 2026-12-23T12:48:19Z
---

Use &EXAMPLE or EXAMPLE.text() where a &str is needed and {EXAMPLE} in format!. The template text holds @HARNESSES@, replaced with jg_hook::harness::KINDS so turning on a harness adapter does not break the example test. In tests, use a name like `nosuch` for an unknown harness: real names such as gemini become available as adapters land.
