---
id: 01MB3F0WN0Y2YY0P8ZFCE4CAB4
kind: gotcha
title: Python SDK tests need sdk/python/.venv; system python3 has no pytest
about:
- sdk/python/**
- sdk/c/**
- sdk/ts/**
links: []
supersedes: []
by:
  agent: a68
  task: tunnel-pair-qr
  branch: master
created: 2026-12-30T12:32:56Z
---

Run `sdk/python/.venv/bin/python -m pytest -q` (CI creates the venv with pip install -e .[test]). TS: `cd sdk/ts && npm test` (builds dist, which is gitignored). C: `make -C sdk/c unit`; new C sources must be added to sdk/c/Makefile LIB_SRC and examples/esp-idf/components/jonggrang/CMakeLists.txt.
