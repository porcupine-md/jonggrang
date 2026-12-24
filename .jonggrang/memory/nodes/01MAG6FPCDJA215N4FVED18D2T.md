---
id: 01MAG6FPCDJA215N4FVED18D2T
kind: convention
title: 'Remote (SSH) calls go through remote::args::RemoteProgram: `jonggrang runtime …` on embedded hosts'
about:
- candi/src/remote/**
links: []
supersedes: []
by:
  agent: a6
  task: remote-enable
  branch: master
created: 2026-12-23T00:58:10Z
---

Never hard-code `candi` in remote command lines, discovery scripts or install paths: use RemoteProgram::current() (name + prefix) or the *_for(program) variants, which tests call with an explicit program. Standalone candi (empty launch prefix) keeps the old `candi` behaviour, so existing candi tests are unchanged.
