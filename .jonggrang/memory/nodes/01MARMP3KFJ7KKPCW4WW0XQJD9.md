---
id: 01MARMP3KFJ7KKPCW4WW0XQJD9
kind: decision
title: 'Board hide state: ledger meta board.hidden; candi sees a hidden board as a board pane in the `hidden` tab'
about:
- crates/jg-cli/src/placement/**
- candi/src/client/shell/**
links: []
supersedes: []
by:
  agent: a30
  task: toggle-board
  branch: master
created: 2026-12-26T07:40:15Z
---

placement/board.rs owns hide/show (team tab placing the board runs with `board: none` while hidden; else it goes back beside its old neighbour with the same split). candi's jonggrang::board_hidden(snapshot, ws) drives the menu labels and toggle_board; with no board pane toggle_board falls back to show_board (create).
