#!/usr/bin/env python3
"""Turn tmux screen captures into an asciicast v2 file (for agg).

  frames2cast.py FRAMES_DIR COLS ROWS        every capture, timed by its name
  frames2cast.py --still FILE.ans COLS ROWS  one screen, for a PNG still
  --redact OLD=NEW (repeatable, first): replace OLD on screen, e.g. the
  real $HOME by ~ (a line keeps its width: padding goes before its last │)

A capture is `tmux capture-pane -e -p` output (lines with SGR colours);
FRAMES_DIR holds files named `<seq>-<seconds>` (record.sh writes them).
Each frame redraws the whole screen, the cursor hidden.
"""
import json
import os
import sys


REDACT = []


def redact(text):
    out = []
    for line in text.split("\n"):
        lost = 0
        for old, new in REDACT:
            if old and old in line:
                lost += line.count(old) * (len(old) - len(new))
                line = line.replace(old, new)
        if lost > 0:
            # Keep the width: pad before the line's last box border.
            i = line.rfind("\u2502")
            line = line[:i] + " " * lost + line[i:] if i >= 0 else line
        out.append(line)
    return "\n".join(out)


def frame(text, rows):
    text = redact(text)
    lines = text.rstrip("\n").split("\n")[:rows]
    body = "\r\n".join("\x1b[0m" + line + "\x1b[0m\x1b[K" for line in lines)
    return "\x1b[?25l\x1b[H\x1b[2J" + body


def main(argv):
    while argv and argv[0] == "--redact":
        old, _, new = argv[1].partition("=")
        REDACT.append((old, new))
        argv = argv[2:]
    still = argv[0] == "--still"
    if still:
        argv = argv[1:]
    src, cols, rows = argv[0], int(argv[1]), int(argv[2])
    header = {"version": 2, "width": cols, "height": rows,
              "env": {"TERM": "xterm-256color"}}
    print(json.dumps(header))
    if still:
        with open(src, encoding="utf-8", errors="replace") as f:
            print(json.dumps([0.0, "o", frame(f.read(), rows)]))
        return
    names = sorted(os.listdir(src))
    for name in names:
        t = float(name.split("-", 1)[1])
        with open(os.path.join(src, name), encoding="utf-8", errors="replace") as f:
            print(json.dumps([round(t, 3), "o", frame(f.read(), rows)]))


if __name__ == "__main__":
    main(sys.argv[1:])
