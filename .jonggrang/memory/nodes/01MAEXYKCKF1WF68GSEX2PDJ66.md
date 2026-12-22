---
id: 01MAEXYKCKF1WF68GSEX2PDJ66
kind: gotcha
title: 'Board team keys call CLI fns that print JSON: the board clears the terminal on Flow::Refresh'
about:
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: board-team-keys
  branch: master
created: 2026-12-22T13:09:47Z
---

tui.rs submit_prompt/cycle_layout call agentcmd::add/stop, rename::run_with and relayout::run_with with json=true, which print to stdout under the alternate screen. ratatui diff-renders, so the board calls term.clear() on Flow::Refresh to repaint fully. Return Flow::Refresh from any key that runs such a fn. The board's add passes force:false (respects max_agents).
