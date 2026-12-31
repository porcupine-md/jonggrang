#!/usr/bin/env python3
"""OSC 7501 helper for e2e/39-program-status.yaml.

Two subcommands:

  emit [--hold-file F] [--bel] [--gap S] PAYLOAD...
      Runs IN a candi pane: writes `ESC ] 7501 ; PAYLOAD ST` (BEL with
      --bel) to the terminal for each payload, in order. A `msg+TEXT` or
      `title+TEXT` field becomes `msg=<base64 of TEXT>` here. `@sized:N:FIELDS`
      sends FIELDS padded (an unknown key) to a sequence of exactly N bytes,
      `@prompt` an OSC 133 A prompt mark,
      `@wait:FILE` pauses until FILE exists (the scenario paces the
      program), `@query` for the `?` feature query: the reply candi writes back is read
      in raw mode and printed as `reply=<escaped>` (and saved to
      $QUERY_OUT when set). With --hold-file the process stays alive (so its
      records stay live) until that file exists, then prints `emit-exit`.

  type PANE COMMAND
      Runs in a scenario step: types COMMAND + Enter into PANE through
      `jonggrang e2e api pane.send_input` (JSON encoded here, so the command
      needs no shell quoting for JSON).

  records PANE
      `pane.program_status` for PANE, one line per record sorted by id
      (`id=/` is the root): `id=… state=… [kind=…] [progress=…] [app=…]
      [message=…] [title=…] seen=… tab=…`, after a `records=N` line.

  status PANE
      `pane.get` for PANE: `agent_status=… agent=… focused=…`.
"""

import base64
import json
import os
import select
import subprocess
import sys
import time


def encode_field(field):
    for key in ("msg", "title"):
        prefix = key + "+"
        if field.startswith(prefix):
            text = field[len(prefix):]
            return key + "=" + base64.b64encode(text.encode()).decode()
    return field


def encode_payload(payload):
    return ":".join(encode_field(f) for f in payload.split(":"))


def read_query_reply(out, end):
    """Send `ESC ] 7501 ; ? <end>` and read the reply candi writes to our stdin."""
    import termios
    import tty

    fd = sys.stdin.fileno()
    old = termios.tcgetattr(fd)
    try:
        tty.setraw(fd)
        out.write("\x1b]7501;?" + end)
        out.flush()
        buf = b""
        deadline = time.time() + 5
        while time.time() < deadline:
            r, _, _ = select.select([fd], [], [], 0.2)
            if r:
                buf += os.read(fd, 4096)
                if buf.endswith(b"\x1b\\") or buf.endswith(b"\x07"):
                    break
    finally:
        termios.tcsetattr(fd, termios.TCSADRAIN, old)
    shown = buf.decode("utf-8", "replace").replace("\x1b", "<ESC>").replace("\x07", "<BEL>")
    path = os.environ.get("QUERY_OUT")
    if path:
        with open(path, "w") as f:
            f.write(shown + "\n")
    out.write("reply=" + shown + "\n")
    out.flush()


def emit(args):
    hold = None
    bel = False
    gap = 0.3
    payloads = []
    i = 0
    while i < len(args):
        a = args[i]
        if a == "--hold-file":
            hold = args[i + 1]
            i += 2
            continue
        if a == "--bel":
            bel = True
        elif a == "--gap":
            gap = float(args[i + 1])
            i += 2
            continue
        else:
            payloads.append(a)
        i += 1
    out = sys.stdout
    end = "\x07" if bel else "\x1b\\"
    for p in payloads:
        if p.startswith("@wait:"):
            while not os.path.exists(p[len("@wait:"):]):
                time.sleep(0.1)
            continue
        if p == "@query":
            read_query_reply(out, end)
        elif p == "@prompt":
            out.write("\x1b]133;A\x1b\\")
        elif p.startswith("@sized:"):
            # @sized:N:FIELDS -> FIELDS plus an unknown `pad` key, the whole
            # sequence (ESC ] 7501 ; ... ESC \) exactly N bytes long.
            _, n, fields = p.split(":", 2)
            head = fields + ":pad="
            payload = head + "x" * (int(n) - len("\x1b]7501;\x1b\\") - len(head))
            out.write("\x1b]7501;" + payload + "\x1b\\")
        else:
            out.write("\x1b]7501;" + encode_payload(p) + end)
        out.flush()
        time.sleep(gap)
    if hold:
        while not os.path.exists(hold):
            time.sleep(0.1)
    out.write("emit-exit\n")
    out.flush()


def type_cmd(pane, command):
    params = {"pane_id": pane, "text": command, "keys": ["enter"]}
    r = subprocess.run(["jonggrang", "e2e", "api", "pane.send_input", json.dumps(params)])
    sys.exit(r.returncode)


def api(method, params):
    r = subprocess.run(
        ["jonggrang", "e2e", "api", method, json.dumps(params)],
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        sys.exit(r.stdout + r.stderr)
    return json.loads(r.stdout)


def records(pane):
    """One line per record of PANE, sorted by id (the root is `/`)."""
    res = api("pane.program_status", {"pane_id": pane})
    panes = res.get("panes", [])
    print("records=%d" % sum(len(p["records"]) for p in panes))
    for p in panes:
        for rec in sorted(p["records"], key=lambda r: r["id"]):
            fields = ["id=" + (rec["id"] or "/"), "state=" + rec["state"]]
            for key in ("kind", "progress", "app", "message", "title"):
                if key in rec:
                    fields.append("%s=%s" % (key, rec[key]))
            fields.append("seen=%s" % str(rec["seen"]).lower())
            fields.append("tab=" + p["tab_id"])
            print(" ".join(fields))


def status(pane):
    """The pane's agent state as candi reports it (pane.get)."""
    p = api("pane.get", {"pane_id": pane})["pane"]
    print(
        "agent_status=%s agent=%s focused=%s"
        % (p.get("agent_status"), p.get("agent", "-"), str(p.get("focused")).lower())
    )


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    cmd, rest = sys.argv[1], sys.argv[2:]
    if cmd == "emit":
        emit(rest)
    elif cmd == "type" and len(rest) == 2:
        type_cmd(rest[0], rest[1])
    elif cmd == "records" and len(rest) == 1:
        records(rest[0])
    elif cmd == "status" and len(rest) == 1:
        status(rest[0])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
