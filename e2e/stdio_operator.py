#!/usr/bin/env python3
"""Drive `jonggrang mcp --operator` over stdio the way a local client does
(e2e/50-native-client-api.yaml, the stdio path).

usage: stdio_operator.py ROOT SESSION PANE MARK

Checks, printing one `ok …` line each (a failure prints `FAIL …`, exit 1):
- concurrent: team_status answers while an events_wait is still pending;
- cancel: notifications/cancelled ends that events_wait without a reply;
- push: events/subscribe delivers a task.added (task MARK added via the CLI);
- pane: pane/subscribe gives {stream}, a snapshot notification, then data
  containing the output of a pane_send; pane/unsubscribe answers {}.
"""
import base64
import json
import queue
import subprocess
import sys
import threading
import time

root, session, pane, mark = sys.argv[1:5]
proc = subprocess.Popen(
    ["jonggrang", "mcp", "--operator", "--mode", "full", "--session", session,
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


def call(i, tool, args):
    send({"jsonrpc": "2.0", "id": i, "method": "tools/call",
          "params": {"name": tool, "arguments": args}})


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
    print("FAIL", what, json.dumps(seen)[-2000:])
    proc.kill()
    sys.exit(1)


send({"jsonrpc": "2.0", "id": 1, "method": "initialize",
      "params": {"protocolVersion": "2025-06-18",
                 "capabilities": {"experimental": {"jonggrang/events": {}}},
                 "clientInfo": {"name": "e2e-stdio", "version": "0"}}})
init = wait_for(lambda m: m.get("id") == 1, 20, "initialize")
caps = init["result"]["capabilities"]["experimental"]
assert caps["jonggrang/events"]["push"] and caps["jonggrang/pane"]["stream"], caps
send({"jsonrpc": "2.0", "method": "notifications/initialized"})
print("ok initialize push=true pane_stream=true")

# kinds: only task events, none of which happen before the cancel below;
# unfiltered, any project event (an agent status, an operator.call) could
# end the wait early and make the concurrency check flaky.
call(2, "events_wait", {"project": root, "kinds": ["task"], "timeout": 50})
time.sleep(0.3)
t0 = time.time()
call(3, "team_status", {"project": root})
r = wait_for(lambda m: m.get("id") == 3, 20, "team_status while events_wait pending")
if any(m.get("id") == 2 for m in seen):
    print("FAIL events_wait answered early", json.dumps(seen)[-1000:])
    sys.exit(1)
print("ok concurrent team_status answered in %.1fs while events_wait pending" % (time.time() - t0))

send({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 2}})
call(4, "host_info", {})
wait_for(lambda m: m.get("id") == 4, 20, "host_info after cancel")
time.sleep(1.5)
while not msgs.empty():
    seen.append(msgs.get())
if any(m.get("id") == 2 for m in seen):
    print("FAIL cancelled events_wait replied")
    sys.exit(1)
print("ok cancel events_wait gave no reply")

send({"jsonrpc": "2.0", "id": 5, "method": "events/subscribe",
      "params": {"subscription": "e2e", "project": root, "kinds": ["task"]}})
wait_for(lambda m: m.get("id") == 5 and "result" in m, 20, "events/subscribe")
subprocess.run(["jonggrang", "task", "add", "--id", mark, "--title", "seen over stdio",
                "--role", "lead", "--accept", "true"], cwd=root, check=True,
               stdout=subprocess.DEVNULL)
n = wait_for(lambda m: m.get("method") == "notifications/jonggrang/events"
             and mark in json.dumps(m), 30, "push task.added")
print("ok push", n["params"]["events"][0]["kind"], mark)

send({"jsonrpc": "2.0", "id": 6, "method": "pane/subscribe",
      "params": {"pane": pane, "scrollback_lines": 50}})
r = wait_for(lambda m: m.get("id") == 6, 20, "pane/subscribe")
stream = r["result"]["stream"]
wait_for(lambda m: m.get("method") == "pane/output" and m["params"]["stream"] == stream
         and m["params"]["kind"] == "snapshot", 20, "snapshot")
print("ok pane snapshot stream=%s" % stream)
call(7, "pane_send", {"pane": pane, "text": "echo STDIO-$((6*7))-%s" % mark, "enter": True})
buf = b""
want = ("STDIO-42-%s" % mark).encode()


def has_output(m):
    global buf
    if m.get("method") == "pane/output" and m["params"].get("kind") == "data" \
            and m["params"]["stream"] == stream:
        buf += base64.b64decode(m["params"]["b64"])
    return want in buf


wait_for(has_output, 30, "pane data")
print("ok pane data", want.decode())
send({"jsonrpc": "2.0", "id": 8, "method": "pane/unsubscribe", "params": {"stream": stream}})
r = wait_for(lambda m: m.get("id") == 8, 20, "pane/unsubscribe")
assert r.get("result") == {}, r
print("ok pane unsubscribed")
proc.stdin.close()
proc.wait(timeout=20)
print("ok closed")
