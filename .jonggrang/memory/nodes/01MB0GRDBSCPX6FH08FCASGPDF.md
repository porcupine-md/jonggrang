---
id: 01MB0GRDBSCPX6FH08FCASGPDF
kind: gotcha
title: C SDK builds tools/call in c->line (jg_call_begin/end); an unopened client returns JG_ESTATE, request left in line
about:
- sdk/c/**
links: []
supersedes: []
by:
  agent: a61
  task: sdk-full-api
  branch: master
created: 2026-12-29T09:05:32Z
---

test_api.c uses this to check generated requests offline without a transport. line_cap now bounds request size (old 512-byte stack buffer gone). New C sources must also be listed in sdk/c/Makefile LIB_SRC and examples/esp-idf/components/jonggrang/CMakeLists.txt.
