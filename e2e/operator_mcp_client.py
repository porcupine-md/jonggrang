#!/usr/bin/env python3
"""A minimal MCP client over stdio, for e2e/36-operator-mcp.yaml.

Usage:
    operator_mcp_client.py [--out DIR] [--name NAME] [--push] -- SERVER ARGV...

It starts SERVER ARGV (e.g. `jonggrang mcp --operator --mode control`),
speaks newline-delimited JSON-RPC 2.0 to it (initialize,
notifications/initialized, then calls), and reads the calls from stdin, one
per line:

    @list                        tools/list: prints the tool names
    TOOL {"arg": "value"}        tools/call TOOL with those arguments
    TOOL {...} ~ REGEX           repeat the call (every 0.5 s, up to 90 s)
                                 until its text matches REGEX

With --push the client opts in to server push at initialize
(capabilities.experimental["jonggrang/events"]) and three more lines work:

    @subscribe {"kinds": [...]}  events/subscribe with those params
    @await REGEX                 read pushed notifications/jonggrang/events
                                 (up to 90 s) until one's JSON matches REGEX;
                                 prints that notification
    @sh COMMAND                  run COMMAND with sh -c, print its output
                                 (also without --push: a hook, a file write)

Notifications that arrive while a request waits for its reply are kept
for the next @await.

`@cursor@` anywhere in a line is replaced by the `cursor` of the last
result that had one (events_wait). Each result is printed as

    >>> N TOOL
    <text>
    <<< N ok|error

and, with --out, also written to DIR/N-TOOL.txt (text only), so a step can
check one call's answer on its own. Standard library only.
"""
import json
import os
import re
import select
import subprocess
import sys
import time

RETRY_FOR = 90.0


class Client:
    def __init__(self, argv, name, push=False):
        self.p = subprocess.Popen(
            argv,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        # Lines are split here (not by the text wrapper), so select() on
        # the pipe never misses a line already read into a buffer.
        self.fd = self.p.stdout.fileno()
        self.buf = b""
        self.next_id = 0
        self.notes = []
        caps = {"experimental": {"jonggrang/events": {}}} if push else {}
        init = self.request(
            "initialize",
            {
                "protocolVersion": "2025-06-18",
                "capabilities": caps,
                "clientInfo": {"name": name, "version": "0"},
            },
        )
        if push and not init.get("capabilities", {}).get("experimental", {}).get(
            "jonggrang/events", {}
        ).get("push"):
            raise SystemExit(f"server offers no push: {json.dumps(init)}")
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, msg):
        self.p.stdin.write(json.dumps(msg) + "\n")
        self.p.stdin.flush()

    def pending(self):
        return b"\n" in self.buf

    def read(self):
        while b"\n" not in self.buf:
            chunk = os.read(self.fd, 65536)
            if not chunk:
                raise SystemExit(f"server closed stdout (exit {self.p.poll()})")
            self.buf += chunk
        line, self.buf = self.buf.split(b"\n", 1)
        line = line.strip()
        return json.loads(line) if line else None

    def request(self, method, params):
        self.next_id += 1
        rid = self.next_id
        self.send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        while True:
            msg = self.read()
            if msg is None:
                continue
            if "id" not in msg and msg.get("method"):
                self.notes.append(msg)
                continue
            if msg.get("id") != rid:
                continue
            if "error" in msg:
                raise SystemExit(f"{method}: JSON-RPC error {msg['error']}")
            return msg["result"]

    def call(self, tool, args):
        r = self.request("tools/call", {"name": tool, "arguments": args})
        text = "".join(c.get("text", "") for c in r.get("content", []))
        return text, bool(r.get("isError"))

    def await_note(self, want):
        """The first pushed notification (kept or new) whose JSON matches."""
        deadline = time.monotonic() + RETRY_FOR
        while True:
            while self.notes:
                msg = self.notes.pop(0)
                text = json.dumps(msg, sort_keys=True)
                if re.search(want, text):
                    return text, False
            left = deadline - time.monotonic()
            if left <= 0:
                return f"no pushed event matched {want!r} in {RETRY_FOR:.0f} s", True
            if not self.pending():
                ready, _, _ = select.select([self.fd], [], [], left)
                if not ready:
                    continue
            msg = self.read()
            if msg is not None and "id" not in msg and msg.get("method"):
                self.notes.append(msg)

    def close(self):
        self.p.stdin.close()
        try:
            self.p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.p.kill()


def main():
    args = sys.argv[1:]
    out_dir, name, push = None, "e2e-operator", False
    while args and args[0] != "--":
        flag = args.pop(0)
        if flag == "--out":
            out_dir = args.pop(0)
        elif flag == "--name":
            name = args.pop(0)
        elif flag == "--push":
            push = True
        else:
            raise SystemExit(f"unknown flag {flag}")
    if not args:
        raise SystemExit("usage: operator_mcp_client.py [--out DIR] [--name N] -- SERVER ARGV...")
    argv = args[1:]
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)
    c = Client(argv, name, push)
    cursor = None
    n = 0
    for raw in sys.stdin:
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        n += 1
        if cursor is not None:
            line = line.replace("@cursor@", cursor)
        if line == "@list":
            tools = c.request("tools/list", {}).get("tools", [])
            tool, text, err = "list", "\n".join(t["name"] for t in tools), False
        elif line.startswith("@subscribe"):
            params = json.loads(line[len("@subscribe"):].strip() or "{}")
            r = c.request("events/subscribe", params)
            tool, text, err = "subscribe", json.dumps(r, sort_keys=True), False
        elif line.startswith("@await "):
            tool = "await"
            text, err = c.await_note(line[len("@await "):].strip())
        elif line.startswith("@sh "):
            r = subprocess.run(
                ["sh", "-c", line[len("@sh "):]], capture_output=True, text=True
            )
            tool, text, err = "sh", (r.stdout + r.stderr).rstrip("\n"), r.returncode != 0
        else:
            tool, _, rest = line.partition(" ")
            rest, _, want = rest.partition(" ~ ")
            arguments = json.loads(rest) if rest.strip() else {}
            deadline = time.monotonic() + RETRY_FOR
            while True:
                text, err = c.call(tool, arguments)
                if not want or re.search(want, text) or time.monotonic() > deadline:
                    break
                time.sleep(0.5)
        try:
            got = json.loads(text)
            if isinstance(got, dict) and isinstance(got.get("cursor"), str):
                cursor = got["cursor"]
        except ValueError:
            pass
        status = "error" if err else "ok"
        print(f">>> {n} {tool}\n{text}\n<<< {n} {status}", flush=True)
        if out_dir:
            with open(os.path.join(out_dir, f"{n}-{tool}.txt"), "w") as f:
                f.write(text + f"\n<<< {status}\n")
    c.close()


if __name__ == "__main__":
    main()
