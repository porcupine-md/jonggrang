#!/usr/bin/env python3
"""Stand-in for an agent's TUI in e2e/52-agent-conversation.yaml: log every
byte typed into the pane, so a scenario can count what was delivered.

Usage: tty_log.py LOGFILE

The terminal goes raw (no echo, no line editing), so each byte arrives as
typed. It is appended to LOGFILE readably: ESC as `<esc>`, CR as `<cr>` plus
a newline, bracketed-paste marks as `<paste>` / `</paste>`, other control
bytes as `<0xNN>`. The same text is shown in the pane. Standard library
only; ends on EOF or SIGHUP.
"""
import os
import sys
import termios
import tty


def readable(data: bytes) -> str:
    text = data.decode("utf-8", "replace")
    text = text.replace("\x1b[200~", "<paste>").replace("\x1b[201~", "</paste>")
    out = []
    for ch in text:
        if ch == "\x1b":
            out.append("<esc>")
        elif ch in "\r\n":
            out.append("<cr>\n")
        elif ord(ch) < 32 or ord(ch) == 127:
            out.append(f"<0x{ord(ch):02x}>")
        else:
            out.append(ch)
    return "".join(out)


def main():
    log = sys.argv[1]
    fd = sys.stdin.fileno()
    old = termios.tcgetattr(fd) if os.isatty(fd) else None
    if old is not None:
        tty.setraw(fd)
    print(f"e2e-tty: logging input to {log}\r", flush=True)
    try:
        while True:
            data = os.read(fd, 4096)
            if not data:
                break
            text = readable(data)
            with open(log, "a") as f:
                f.write(text)
            sys.stdout.write(text.replace("\n", "\r\n"))
            sys.stdout.flush()
    finally:
        if old is not None:
            termios.tcsetattr(fd, termios.TCSADRAIN, old)


if __name__ == "__main__":
    main()
