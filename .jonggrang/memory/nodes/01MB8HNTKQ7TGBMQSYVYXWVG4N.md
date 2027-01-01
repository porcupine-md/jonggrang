---
id: 01MB8HNTKQ7TGBMQSYVYXWVG4N
kind: gotcha
title: Bash guard blocks test code that spreads process.env / writes the word `env` in heredocs
about:
- sdk/ts/test/**
- sdk/python/tests/**
links: []
supersedes: []
by:
  agent: a113
  task: t29
  branch: master
created: 2027-01-01T11:55:31Z
---

A test passing `{...process.env, X}` to spawn is DENIED by the secrets hook (even inside the .mjs file it runs). Pass settings to fake servers as argv flags (sdk/ts/test/fake-operator.mjs, sdk/python/tests/fake_operator.py take --log/--stubborn/--fail). Heredoc edits containing `env` are also denied: use Edit.
