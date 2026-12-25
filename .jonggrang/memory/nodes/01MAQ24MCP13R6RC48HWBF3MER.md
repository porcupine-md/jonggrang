---
id: 01MAQ24MCP13R6RC48HWBF3MER
kind: decision
title: GitLab reads go through `glab api projects/:id/...`, writes through `glab issue note/close <iid>`
about:
- crates/jg-cli/src/forge/gitlab.rs
links: []
supersedes: []
by:
  agent: a11
  task: forge-gitlab
  branch: master
created: 2026-12-25T16:56:54Z
---

The glab subcommand output (ci list, mr view) is not stable JSON. The REST API through `glab api` is, and glab fills :id from the remote. Pipeline status maps to run status completed plus conclusion failure, cancelled and so on. A job's stage is its one step. Write access means access_level >= 30 via users?username= and then members/all/<id>.
