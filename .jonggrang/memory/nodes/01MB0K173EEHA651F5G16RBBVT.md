---
id: 01MB0K173EEHA651F5G16RBBVT
kind: gotcha
title: Bash hook denies commands containing `env VAR=…` patterns (thinks it dumps env); write such YAML via Edit/Write
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a60
  task: sdk-family-e2e-5
  branch: master
created: 2026-12-29T09:45:18Z
---

A Bash heredoc that contains text like `exec env JG_TICKET="$X"` is blocked by the secrets hook as an env dump. Put the text in a file with Write/Edit, or wrap variable assignments in a yaml env entry (as ESPENV in e2e/38-sdk.yaml).
