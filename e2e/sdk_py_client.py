#!/usr/bin/env python3
"""The Python SDK (sdk/python/src) driven by the `sdk` e2e scenario
(e2e/38-sdk.yaml) over lite. The device key and the paired host live in
$SDK_DIR (the sandbox's), never in a real config dir.

  sdk_py_client.py pair ADDR HOST_ID CODE NAME
  sdk_py_client.py status NAME PROJECT        team_status as JSON
  sdk_py_client.py add NAME PROJECT ID         task_add
  sdk_py_client.py watch NAME PROJECT MATCH    events until one contains MATCH

Errors print `error <Kind>: <message>` and exit 1.
"""
import asyncio
import json
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "sdk", "python", "src"))

from jonggrang_sdk import Client, JonggrangError  # noqa: E402


async def main(argv):
    d = os.environ.get("SDK_DIR")
    if not d:
        print("SDK_DIR is not set", file=sys.stderr)
        return 2
    c = Client.from_dir(d)
    cmd, args = (argv[0], argv[1:]) if argv else ("", [])
    if cmd == "pair":
        addr, host_id, code, name = args
        m = await c.pair_lite(addr, host_id, code, name, machine_name=name)
        print(f"paired as {m.mode} with {m.id} over {m.ticket}", flush=True)
        return 0
    if cmd not in ("status", "add", "watch"):
        print("usage: sdk_py_client.py pair|status|add|watch ...", file=sys.stderr)
        return 2
    op = await c.operator(args[0], project=args[1])
    try:
        if cmd == "status":
            print(json.dumps(await op.team_status(), indent=2))
        elif cmd == "add":
            print(await op.task_add("added from Python", id=args[2], role="lead", accept="true"))
        else:
            print("watching", flush=True)
            async for ev in op.events(kinds=["task"], timeout=10):
                line = json.dumps(ev)
                print(f"event {line}", flush=True)
                if args[2] in line:
                    break
    finally:
        await op.close()
    return 0


if __name__ == "__main__":
    try:
        code = asyncio.run(main(sys.argv[1:]))
    except JonggrangError as e:
        print(f"error {type(e).__name__}: {e}", file=sys.stderr, flush=True)
        code = 1
    sys.exit(code)
