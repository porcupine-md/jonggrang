---
id: 01MAR0HSKZA2MJ5EY9J10AS3J7
kind: gotcha
title: 'Bot pickup in e2e: the first `bot run --once` takes ~90s (branch settle waits for the fake lead)'
about:
- e2e/*bot*.yaml
- crates/jg-cli/src/bot/pickup/**
links: []
supersedes: []
by:
  agent: a19
  task: bot-e2e-2
  branch: master
created: 2026-12-26T01:48:23Z
---

bot/pickup/world.rs runs `jonggrang branch <b> --no-interactive` without --settle-secs; the fake harness lead never reads as ready, so up waits its full 90s settle. Give any e2e step that triggers a pickup a timeout of 180s or more (e2e/32-bot.yaml uses 240).
