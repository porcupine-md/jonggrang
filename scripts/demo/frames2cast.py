#!/usr/bin/env python3
"""Turn tmux screen captures into an asciicast v2 file (for agg).

  frames2cast.py FRAMES_DIR COLS ROWS        every capture, timed by its name
  frames2cast.py --still FILE.ans COLS ROWS  one screen, for a PNG still
  --redact OLD=NEW (repeatable, first): replace OLD on screen, e.g. the
  real $HOME by ~ (borders keep their columns: each replacement is padded
  back before the first right border after it: │ ┃ ║ ┤ ┐ ┘ ╮ ╯)
  --self-test: check the redaction

A capture is `tmux capture-pane -e -p` output (lines with SGR colours);
FRAMES_DIR holds files named `<seq>-<seconds>` (record.sh writes them).
Each frame redraws the whole screen, the cursor hidden.
"""
import json
import os
import sys


REDACT = []
# Box characters that close a cell or a box on its right side.
RIGHT_BORDERS = "\u2502\u2503\u2551\u2524\u2510\u2518\u256e\u256f"


def redact_line(line):
    """Replace every OLD by NEW. Each shortened replacement is padded back
    to its width just before the first right border after it, so text and
    borders to its right stay in their columns. With no border after it,
    nothing is padded (the rest of the line moves left)."""
    for old, new in REDACT:
        if not old:
            continue
        lost = len(old) - len(new)
        out, i = "", 0
        while True:
            j = line.find(old, i)
            if j < 0:
                out += line[i:]
                break
            out += line[i:j] + new
            i = j + len(old)
            if lost > 0:
                k = next((n for n in range(i, len(line)) if line[n] in RIGHT_BORDERS), -1)
                if k >= 0:
                    # Copy up to the border, pad, continue from the border.
                    out += line[i:k] + " " * lost
                    i = k
        line = out
    return line


def redact(text):
    return "\n".join(redact_line(line) for line in text.split("\n"))


def self_test():
    REDACT[:] = [("/home/me", "~")]
    cases = [
        # sidebar border left of the text, pane border right of it
        ("side \u2502 cd /home/me/x   \u2502", "side \u2502 cd ~/x          \u2502"),
        # rounded box end
        ("\u256d /home/me \u256e", "\u256d ~        \u256e"),
        ("\u2502 /home/me \u256f", "\u2502 ~        \u256f"),
        ("\u251c /home/me \u2524", "\u251c ~        \u2524"),
        # two panes: pad each before its own right border
        ("\u2502/home/me \u2502/home/me \u2502", "\u2502~        \u2502~        \u2502"),
        # no border to the right: no padding
        ("\u2502 cd /home/me", "\u2502 cd ~"),
        ("nothing to do \u2502", "nothing to do \u2502"),
    ]
    bad = 0
    for src, want in cases:
        got = redact_line(src)
        if got != want:
            bad += 1
            print(f"FAIL {src!r}\n  got  {got!r}\n  want {want!r}")
    print(f"{len(cases) - bad}/{len(cases)} redact cases ok")
    return 1 if bad else 0


def frame(text, rows):
    text = redact(text)
    lines = text.rstrip("\n").split("\n")[:rows]
    body = "\r\n".join("\x1b[0m" + line + "\x1b[0m\x1b[K" for line in lines)
    return "\x1b[?25l\x1b[H\x1b[2J" + body


def main(argv):
    if argv[:1] == ["--self-test"]:
        sys.exit(self_test())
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
