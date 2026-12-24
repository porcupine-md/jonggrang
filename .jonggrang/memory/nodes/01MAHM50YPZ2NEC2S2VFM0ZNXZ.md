---
id: 01MAHM50YPZ2NEC2S2VFM0ZNXZ
kind: gotcha
title: 'Debug and release candi builds use different config dirs (candi-dev vs candi): they never see each other''s sessions'
about:
- candi/src/config/io.rs
- candi/src/server/**
- candi/src/remote/**
links: []
supersedes: []
by:
  agent: a12
  task: session-auto-upgrade
  branch: master
created: 2026-12-23T14:16:15Z
---

config::app_dir_name() is 'candi-dev' under debug_assertions. To smoke-test a debug client against a release server, use a scratch XDG_CONFIG_HOME and symlink candi-dev -> candi in it, plus [experimental] allow_nested = true (agents run inside candi panes). Attach under `script -qec "stty rows 30 cols 120; timeout N <bin> runtime --session S" /dev/null`, or it fails with a zero-sized grid.
