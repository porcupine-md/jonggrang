---
id: 01MAF7DWQJ5HQQVMGDFR4MQ9NK
kind: gotcha
title: 'jg-mcp instructions string is a format! string: escape braces in prose'
about:
- crates/jg-mcp/src/lib.rs
links: []
supersedes: []
by:
  agent: a5
  task: ab-release
  branch: master
created: 2026-12-22T15:55:25Z
---

Server::instructions() is a format! string: prose braces must be escaped (task_wait {{path}}), and it is role-specific (lead / reviewer / worker sentences). task_list's status enum schema now lists approval (TaskStatus::parse accepted it before but the schema did not).
