---
id: 01MBA2EXSEGHD7JM76SYV2J4T1
kind: gotcha
title: Repro candi multi-client bugs with a debug server and script+fifo clients; pkill -f can kill your own shell
about:
- candi/src/server/**
- e2e/**
links: []
supersedes: []
by:
  agent: a119
  task: scroll-jump-on-prompt
  branch: master
created: 2027-01-02T02:08:05Z
---

`target/debug/jonggrang runtime --session X server` uses ~/.config/candi-dev/sessions/X/candi.sock. Attach clients as `script -q -f -c "stty rows R cols C; exec target/debug/jonggrang runtime --session X" log < fifo` with a writer holding each fifo open; `printf 'x\177' > fifo` is a keypress. pane.list scroll.viewport_rows shows the size. Never `pkill -f <pattern>` with the pattern in the same bash command: it matches and kills the tool's own shell (exit 144). Use pgrep with a bracketed pattern instead.
