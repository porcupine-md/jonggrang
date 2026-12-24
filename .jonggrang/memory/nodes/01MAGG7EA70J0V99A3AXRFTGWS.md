---
id: 01MAGG7EA70J0V99A3AXRFTGWS
kind: gotcha
title: 'Endpoint requests are serial per endpoint (60s timeout): never hold one open for a slow job'
about:
- candi/src/client/**
- candi/src/api/**
- candi/src/app/api/**
links: []
supersedes: []
by:
  agent: a6
  task: shell-jonggrang-on-server
  branch: master
created: 2026-12-23T03:48:25Z
---

client/endpoint_commands.rs keeps one in-flight request per endpoint lane. A long deferred response blocks focus, split and every other action behind it. Long work should return a job id at once and be polled, as jonggrang.exec does.
