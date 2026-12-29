---
id: 01MB0N9YS8E3BTHWJJSHXHD5MT
kind: convention
title: 'Run `cargo fmt --all --check` before task_done: the gate on many tasks skips it, but CI''s first step fails on it'
about:
- crates/**/*.rs
links: []
supersedes: []
by:
  agent: a63
  task: ci-fmt-fix
  branch: master
created: 2026-12-29T10:25:01Z
---

api-spec landed unformatted files and broke CI on main at rustfmt, which hid every later step. The repo has no rustfmt.toml, so the defaults apply (gen_api.py pipes through `rustfmt --edition 2021`, which gives the same result).
