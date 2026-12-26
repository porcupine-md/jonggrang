---
id: 01MAQXW6MVC5PB1JWQ3YSX4457
kind: module
title: Bot pickup state lives in State::work["pickup"].issues; relay reads it via pickup::entries / team_for
about:
- crates/jg-cli/src/bot/**
links: []
supersedes: []
by:
  agent: a18
  task: bot-pickup
  branch: master
created: 2026-12-26T01:01:38Z
---

Entry = issue, branch, worktree dir, status (queued/running/pr/stopped/failed), assigned flag, pr/pr_url, reason. Only `assigned` entries stop when the bot is unassigned. Side effects (gh/glab, jonggrang branch/down, git push) go through the World trait (pickup/world.rs Real); tests use a fake World + fake forge.
