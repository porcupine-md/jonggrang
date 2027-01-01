#!/usr/bin/env python3
"""Drive the operator's interactive terminal over stdio, in control mode
(e2e/50-native-client-api.yaml, the TTY path). Nobody is attached to the
sandbox session, so any call that needs a confirm is denied.

usage: tty_operator.py ROOT SESSION SHARED_PANE MARK

Checks, printing one `ok …` line each (a failure prints `FAIL …`, exit 1):
- open: pane_open_shell gives an owned pane with a qualified id;
- write: pane_write of raw bytes (base64 `echo …\\r`) runs with no confirm,
  and the output shows on the pane's stream;
- resize: pane_resize of the owned pane answers with the new size;
- shared: pane_resize of SHARED_PANE (the user's shell) is refused, and a
  pane_write to it still needs a confirm (confirm_nobody);
- close: pane_close of the owned pane runs with no confirm;
- named: pane_open_shell with a name titles the pane: its result and
  pane_list show the name (as name and title), then it closes.
"""
import base64
import json
import queue
import subprocess
import sys
import threading
import time

root, session, shared, mark = sys.argv[1:5]
proc = subprocess.Popen(
    ["jonggrang", "mcp", "--operator", "--mode", "control", "--session", session,
     "--project", root],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
msgs = queue.Queue()
seen = []


def reader():
    for line in proc.stdout:
        line = line.strip()
        if line:
            msgs.put(json.loads(line))


threading.Thread(target=reader, daemon=True).start()


def send(m):
    proc.stdin.write(json.dumps(m) + "\n")
    proc.stdin.flush()


def fail(what):
    print("FAIL", what, json.dumps(seen)[-2000:])
    proc.kill()
    sys.exit(1)


def wait_for(pred, secs, what):
    end = time.time() + secs
    for m in seen:
        if pred(m):
            return m
    while time.time() < end:
        try:
            m = msgs.get(timeout=max(0.05, end - time.time()))
        except queue.Empty:
            break
        seen.append(m)
        if pred(m):
            return m
    fail(what)


ids = [100]


def call(tool, args, secs=30):
    """Call a tool: (is_error, text)."""
    ids[0] += 1
    i = ids[0]
    send({"jsonrpc": "2.0", "id": i, "method": "tools/call",
          "params": {"name": tool, "arguments": args}})
    r = wait_for(lambda m: m.get("id") == i, secs, tool)
    if "error" in r:
        return True, json.dumps(r["error"])
    res = r["result"]
    text = "".join(c.get("text", "") for c in res.get("content", []))
    return bool(res.get("isError")), text


send({"jsonrpc": "2.0", "id": 1, "method": "initialize",
      "params": {"protocolVersion": "2025-06-18",
                 "capabilities": {"experimental": {"jonggrang/events": {}}},
                 "clientInfo": {"name": "e2e-tty", "version": "0"}}})
wait_for(lambda m: m.get("id") == 1, 20, "initialize")
send({"jsonrpc": "2.0", "method": "notifications/initialized"})

err, text = call("pane_open_shell", {"project": root})
if err:
    fail("pane_open_shell: " + text)
opened = json.loads(text)
pane = opened["pane"]
if not opened.get("owned") or opened.get("qualified_id") != "%s/%s" % (session, pane.split("/")[-1]):
    fail("pane_open_shell result: " + text)
print("ok open pane=%s qualified=%s" % (pane, opened["qualified_id"]))

send({"jsonrpc": "2.0", "id": 2, "method": "pane/subscribe",
      "params": {"pane": pane, "scrollback_lines": 20}})
stream = wait_for(lambda m: m.get("id") == 2, 20, "pane/subscribe")["result"]["stream"]
wait_for(lambda m: m.get("method") == "pane/output" and m["params"]["stream"] == stream
         and m["params"]["kind"] == "snapshot", 20, "snapshot")
time.sleep(1.0)  # let the shell print its prompt

raw = ("echo TTY-$((6*7))-%s\r" % mark).encode()
err, text = call("pane_write", {"pane": pane, "data": base64.b64encode(raw).decode()})
if err:
    fail("pane_write owned: " + text)
buf = b""
want = ("TTY-42-%s" % mark).encode()


def has_output(m):
    global buf
    if m.get("method") == "pane/output" and m["params"].get("kind") == "data" \
            and m["params"]["stream"] == stream:
        buf += base64.b64decode(m["params"]["b64"])
    return want in buf


wait_for(has_output, 30, "pane data after pane_write")
print("ok write no confirm, stream shows", want.decode())

# A command typed without Enter, then a lone utf8 "\r" as its own write: the
# whitespace-only data must go through byte-exact and run the command.
err, text = call("pane_write", {"pane": pane, "data": "echo LONE-CR-$((2+3))-%s" % mark, "encoding": "utf8"})
if err:
    fail("pane_write command without Enter: " + text)
time.sleep(0.5)
err, text = call("pane_write", {"pane": pane, "data": "\r", "encoding": "utf8"})
if err:
    fail("pane_write lone \\r (utf8): " + text)
want = ("LONE-CR-5-%s" % mark).encode()  # only the run prints 5
buf = b""
wait_for(has_output, 30, "pane output after a lone \\r")
print("ok lone CR runs", want.decode())

err, text = call("pane_resize", {"pane": pane, "cols": 100, "rows": 30})
if err or '"cols": 100' not in text or '"rows": 30' not in text:
    fail("pane_resize owned: " + text)
print("ok resize cols=100 rows=30")

err, text = call("pane_resize", {"pane": shared, "cols": 100, "rows": 30})
if not err or "refused: pane shared with the local UI" not in text:
    fail("pane_resize shared not refused: " + text)
print("ok shared resize refused")
err, text = call("pane_write", {"pane": shared, "data": "echo no\r", "encoding": "utf8"}, 60)
if not err or "nobody attached to confirm" not in text:
    fail("pane_write shared did not need a confirm: " + text)
print("ok shared write needs confirm (confirm_nobody)")

send({"jsonrpc": "2.0", "id": 3, "method": "pane/unsubscribe", "params": {"stream": stream}})
wait_for(lambda m: m.get("id") == 3, 20, "pane/unsubscribe")
err, text = call("pane_close", {"pane": pane})
if err:
    fail("pane_close owned: " + text)
print("ok close no confirm")

name = "srv %s" % mark
err, text = call("pane_open_shell", {"project": root, "name": name})
if err:
    fail("pane_open_shell with a name: " + text)
named = json.loads(text)
if named.get("name") != name:
    fail("pane_open_shell name in result: " + text)
err, text = call("pane_list", {"project": root})
if err:
    fail("pane_list: " + text)
rows = [p for p in json.loads(text)["panes"] if p["id"] == named["pane"]]
if not rows or rows[0].get("name") != name or rows[0].get("title") != name:
    fail("pane_list does not show the name %r: %s" % (name, rows))
print("ok named pane in pane_list:", name)
err, text = call("pane_close", {"pane": named["pane"]})
if err:
    fail("pane_close named: " + text)
proc.stdin.close()
proc.wait(timeout=20)
print("ok closed")
