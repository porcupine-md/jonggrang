"""A fake ``jonggrang mcp --operator`` for the stdio tests: JSON-RPC lines on
stdin/stdout, push events, pane/output streams, cancel, out-of-order replies.

Arguments: ``--log FILE`` gets one JSON line per message received (plus
``{"pid"}`` first); ``--stubborn`` keeps running after stdin closes (the
client must kill it); ``--fail`` exits 3 with a message on stderr before
answering. Other arguments are ignored."""

import base64
import json
import os
import signal
import sys
import threading
import time

argv = sys.argv[1:]
log_file = argv[argv.index("--log") + 1] if "--log" in argv else None
lock = threading.Lock()


def log(o):
    if log_file:
        with open(log_file, "a") as f:
            f.write(json.dumps(o) + "\n")


def out(o):
    with lock:
        sys.stdout.write(json.dumps(o) + "\n")
        sys.stdout.flush()


def reply(i, result):
    out({"jsonrpc": "2.0", "id": i, "result": result})


def error(i, code, message):
    out({"jsonrpc": "2.0", "id": i, "error": {"code": code, "message": message}})


def text(i, t):
    reply(i, {"content": [{"type": "text", "text": t}], "isError": False})


log({"pid": os.getpid()})
if "--fail" in argv:
    sys.stderr.write("jonggrang: no such project\n")
    sys.exit(3)
if "--stubborn" in argv:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)

push = False
for line in iter(sys.stdin.readline, ""):
    m = json.loads(line)
    log(m)
    p = m.get("params") or {}
    meth = m.get("method")
    i = m.get("id")
    if meth == "initialize":
        push = "jonggrang/events" in (p.get("capabilities") or {}).get("experimental", {})
        exp = {"jonggrang/pane": {"stream": True}}
        if push:
            exp["jonggrang/events"] = {"push": True}
        reply(i, {"protocolVersion": p["protocolVersion"],
                  "serverInfo": {"name": "jonggrang-operator"},
                  "capabilities": {"tools": {}, "experimental": exp},
                  "jonggrang": {"mode": "read-only"}})
    elif meth == "tools/call":
        name = p["name"]
        if name == "slow":
            threading.Timer(0.2, text, (i, '"slow"')).start()
        elif name == "team_status":
            text(i, '{"ok": true}')
        elif name == "events_wait":
            pass  # never answered: the client cancels it
        else:
            text(i, "?")
    elif meth == "events/subscribe":
        if not push:
            error(i, -32601, "no push")
            continue
        sub = p.get("subscription", "s1")
        reply(i, {"subscription": sub, "cursor": "c1", "reset": p.get("cursor") == "old"})
        ev = "notifications/jonggrang/events"
        out({"jsonrpc": "2.0", "method": ev, "params": {"subscription": "other", "cursor": "x", "events": [{"kind": "nope"}]}})
        out({"jsonrpc": "2.0", "method": ev, "params": {"subscription": sub, "cursor": "c2", "events": [{"kind": "task.added"}, {"kind": "task.done"}]}})
        out({"jsonrpc": "2.0", "method": ev, "params": {"subscription": sub, "cursor": "c3", "events": [{"kind": "review.approved"}]}})
    elif meth in ("events/unsubscribe", "pane/unsubscribe", "ping"):
        reply(i, {})
    elif meth == "pane/subscribe":
        pane = p["pane"]
        if pane == "nope":
            error(i, -32602, "no such pane")
            continue
        stream = f"p{i}"

        def po(**o):
            out({"jsonrpc": "2.0", "method": "pane/output", "params": {"stream": stream, "pane": pane, **o}})

        # The first frame before the reply: the client must keep it.
        po(kind="snapshot", snapshot={"cols": 80, "rows": 24, "alternate_screen": False, "scrollback": "",
                                      "screen": "$ ", "scrollback_lines": p.get("scrollback_lines")})
        reply(i, {"stream": stream, "pane": pane})
        po(kind="data", b64=base64.b64encode(b"hi\r\n").decode())
        po(kind="future-kind")
        po(kind="resize", cols=100, rows=30)
        if pane == "w1:err":
            po(kind="error", message="candi went away")
        elif pane == "w1:lag":
            po(kind="lagged")
        elif pane != "w1:live":
            po(kind="exit", code=0)
    elif i is not None:
        error(i, -32601, "unknown")

log({"eof": True})
if "--stubborn" in argv:
    while True:
        time.sleep(1)
