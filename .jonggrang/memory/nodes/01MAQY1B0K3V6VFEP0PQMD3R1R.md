---
id: 01MAQY1B0K3V6VFEP0PQMD3R1R
kind: fact
title: Forge::pr_meta and Forge::pr_diff have default impls that bail, so test fakes need not implement them
about:
- crates/jg-cli/src/forge.rs
- crates/jg-cli/src/forge/**
links: []
supersedes: []
by:
  agent: a16
  task: bot-review
  branch: master
created: 2026-12-26T01:04:26Z
---

GitHub: gh api repos/{owner}/{repo}/pulls/N (head.repo null or different full_name = fork) and gh pr diff N. GitLab: projects/:id/merge_requests/N (source_project_id != target_project_id = fork) and glab mr diff N --raw. Parsers are forge::github::pr_meta and forge::gitlab::mr_meta.
