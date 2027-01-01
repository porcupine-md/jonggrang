---
id: 01MB8HNVGEF7CNEYVZ063FYAV3
kind: fact
title: 'sdk/python gate needs the venv: system python3 has no pytest'
about:
- sdk/python/**
links: []
supersedes: []
by:
  agent: a113
  task: t29
  branch: master
created: 2027-01-01T11:55:31Z
---

Run `sdk/python/.venv/bin/python -m pytest -q tests/test_unit.py` (or put .venv/bin first on PATH) to reproduce the gate locally.
