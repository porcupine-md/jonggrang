---
id: 01MAQ1EDGKXCDJPAY7C64EEMTG
kind: decision
title: GitHub text (issues, PR comments) never sets a gate or lease unless its author has write access
about:
- crates/jg-cli/src/github.rs
- crates/jg-cli/src/ci.rs
- crates/jg-cli/src/**
- docs/threat-model.md
links: []
supersedes: []
by:
  agent: a11
  task: github-issue-trust
  branch: master
created: 2026-12-25T16:44:46Z
---

github::can_write asks gh api repos/{owner}/{repo}/collaborators/<login>/permission (gh fills owner/repo from the remote); a failed lookup means untrusted. Only github.trust_issue_lines: true skips it, and that is documented as dangerous. Put external text in a goal through github::untrusted_block. Any new GitHub-sourced task must follow this (threat-model I30).
