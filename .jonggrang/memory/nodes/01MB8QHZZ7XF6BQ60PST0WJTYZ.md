---
id: 01MB8QHZZ7XF6BQ60PST0WJTYZ
kind: gotcha
title: Python result TypedDicts with keyword keys (from) use functional Required + Optional TypedDicts joined by a class
about:
- sdk/python/scripts/gen.py
- sdk/python/src/jonggrang_sdk/__init__.py
links: []
supersedes: []
by:
  agent: a108
  task: op-typed-results
  branch: master
created: 2027-01-01T13:38:17Z
---

A functional TypedDict cannot inherit, so a key like `from` is handled as _XRequired = TypedDict(...), _XOptional = TypedDict(..., total=False), class X(_XRequired, _XOptional). The package re-exports _tools.__all__ (TOOLS, RESULT_TYPES and every result type).
