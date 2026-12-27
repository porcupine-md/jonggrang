#!/usr/bin/env python3
"""A minimal MCP client over stdio, for e2e/36-operator-mcp.yaml.

Usage:
    operator_mcp_client.py [--out DIR] [--name NAME] -- SERVER ARGV...

It starts SERVER ARGV (e.g. `jonggrang mcp --operator --mode control`),
speaks newline-delimited JSON-RPC 2.0 to it (initialize,
notifications/initialized, then calls), and reads the calls from stdin, one
per line:

    @list                        tools/list: prints the tool names
    TOOL {"arg": "value"}        tools/call TOOL with those arguments
    TOOL {...} ~ REGEX           repeat the call (every 0.5 s, up to 90 s)
                                 until its text matches REGEX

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
import subprocess
import sys
import time

RETRY_FOR = 90.0


class Client:
    def __init__(self, argv, name):
        self.p = subprocess.Popen(
            argv,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        self.next_id = 0
        self.request(
            "initialize",
            {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": name, "version": "0"},
            },
        )
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, msg):
        self.p.stdin.write(json.dumps(msg) + "\n")
        self.p.stdin.flush()

    def request(self, method, params):
        self.next_id += 1
        rid = self.next_id
        self.send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise SystemExit(f"server closed stdout (exit {self.p.poll()})")
            line = line.strip()
            if not line:
                continue
            msg = json.loads(line)
            if msg.get("id") != rid:
                continue
            if "error" in msg:
                raise SystemExit(f"{method}: JSON-RPC error {msg['error']}")
            return msg["result"]

    def call(self, tool, args):
        r = self.request("tools/call", {"name": tool, "arguments": args})
        text = "".join(c.get("text", "") for c in r.get("content", []))
        return text, bool(r.get("isError"))

    def close(self):
        self.p.stdin.close()
        try:
            self.p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.p.kill()


def main():
    args = sys.argv[1:]
    out_dir, name = None, "e2e-operator"
    while args and args[0] != "--":
        flag = args.pop(0)
        if flag == "--out":
            out_dir = args.pop(0)
        elif flag == "--name":
            name = args.pop(0)
        else:
            raise SystemExit(f"unknown flag {flag}")
    if not args:
        raise SystemExit("usage: operator_mcp_client.py [--out DIR] [--name N] -- SERVER ARGV...")
    argv = args[1:]
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)
    c = Client(argv, name)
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
