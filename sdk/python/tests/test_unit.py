"""Offline tests: lite vectors shared with the Rust and C SDKs, constants
against the spec, generated-method coverage, key storage, framing."""

from __future__ import annotations

import asyncio
import inspect
import json
import os
import stat
import subprocess
import sys
from pathlib import Path

import pytest
from typing import Any, List

import jonggrang_sdk as jg
from jonggrang_sdk import lite, protocol
from jonggrang_sdk._tools import TOOLS, AsyncTools, SyncTools

SDK = Path(__file__).resolve().parents[1]
REPO = SDK.parents[1]
SPEC = json.loads((REPO / "docs/api/jonggrang-api.json").read_text())
VECTORS = dict(
    line.split("=", 1)
    for line in (REPO / "sdk/c/tests/lite_vectors.txt").read_text().splitlines()
    if line and not line.startswith("#")
)


def v(name: str) -> bytes:
    return bytes.fromhex(VECTORS[name])


# --- lite: byte for byte with sdk/c/tests/lite_vectors.txt ---


def test_keys_match_vectors() -> None:
    assert lite.ed25519_public(v("device_seed")) == v("device_id")
    assert lite.ed25519_public(v("host_seed")) == v("host_id")
    assert lite.x25519_secret(v("device_seed")) == v("device_x25519_secret")
    assert lite.x25519_public(v("host_id")) == v("host_x25519_public")
    assert lite.x25519_public(bytes(32)) is None, "low order"
    # RFC 8032 7.1 test 1, and the converted keys agree.
    seed = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
    pub = lite.ed25519_public(seed)
    assert pub.hex() == "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    assert lite.x25519_public(pub) == lite._x25519_base(lite.x25519_secret(seed))


def handshake() -> lite.Transport:
    init = lite.Initiator(v("device_seed"), v("host_id"), v("device_ephemeral"))
    assert init.hello(v("alpn"), 2048) == v("hello")
    t = init.finish(v("reply"))
    assert t.handshake_hash == v("handshake_hash")
    assert t.send_max == 4096 and t.recv_max == 2048
    return t


def test_handshake_and_records_match_vectors() -> None:
    t = handshake()
    assert t.seal_data(v("device_data_plain")) == v("device_data_record")
    rec = v("host_data_record")
    assert lite.take_message(rec) == (2, len(rec))
    assert t.open(rec[2:]) == lite.Data(v("host_data_plain"))
    close = v("host_close_record")
    assert t.open(close[2:]) == lite.Close(2, "revoked by the host")


def test_refused_reply_is_typed() -> None:
    init = lite.Initiator(v("device_seed"), v("host_id"), v("device_ephemeral"))
    init.hello(v("alpn"), 2048)
    with pytest.raises(jg.NotPaired, match="not paired"):
        init.finish(v("refused_reply"))


def test_tampered_reply_fails() -> None:
    init = lite.Initiator(v("device_seed"), v("host_id"), v("device_ephemeral"))
    init.hello(v("alpn"), 2048)
    bad = bytearray(v("reply"))
    bad[-1] ^= 1
    with pytest.raises(jg.ProtocolError):
        init.finish(bytes(bad))


def test_records_split_at_max_data() -> None:
    t = handshake()
    wire = t.seal_data(b"x" * 10000)
    n, off = 0, 0
    while off < len(wire):
        s, e = lite.take_message(wire[off:])
        assert e - s <= t.send_max
        off += e
        n += 1
    assert n == 3  # 4079 bytes of data per 4096-byte record
    assert lite.take_message(b"\x00") is None
    assert lite.take_message(b"\x00\x03ab") is None
    assert lite.frame(b"abc") == b"\x00\x03abc"


# --- constants against the spec ---


def test_constants_match_spec() -> None:
    p = SPEC["protocol"]
    assert protocol.STREAM_HEADER.hex() == p["stream_header"]["bytes_hex"]
    assert protocol.ALPN_PAIR.decode() == p["pairing"]["alpn"]
    assert protocol.ALPN_OPERATOR.decode() == p["operator_stream"]["alpn"]
    assert protocol.MAX_LINE_BYTES == p["operator_stream"]["max_line_bytes"]
    assert {c["name"]: c["code"] for c in p["close_codes"]} == protocol.CLOSE_CODES
    assert list(protocol.DEVICE_MODES) == p["device_modes"]
    lp = p["lite"]
    assert protocol.LITE_PORT == lp["default_port"]
    assert protocol.LITE_WS_PATH == lp["websocket_path"]
    assert lite.PROLOGUE.decode() == lp["prologue"]
    assert lite.PROTOCOL_NAME.decode() == lp["noise"]
    assert lite.HELLO_VERSION == lp["hello_version"]
    assert [lite.MIN_RECORD, lite.MAX_MESSAGE] == lp["max_record_range"]
    assert sorted(k.decode() for k in protocol.LITE_KINDS) == sorted(lp["kinds"])
    assert {r["name"]: r["type"] for r in lp["record_types"]} == {
        "data": lite.RECORD_DATA,
        "close": lite.RECORD_CLOSE,
    }
    rpc = SPEC["operator"]["rpc"]
    assert list(protocol.MCP_PROTOCOL_VERSIONS) == rpc["protocolVersions"]
    assert protocol.SERVER_NAME == rpc["serverName"]
    if "term_stream" in p and "alpn" in p["term_stream"]:
        assert protocol.ALPN_TERM.decode() == p["term_stream"]["alpn"]


# --- generated methods ---


def test_generated_tools_are_current() -> None:
    r = subprocess.run([sys.executable, str(SDK / "scripts/gen.py"), "--check"])
    assert r.returncode == 0, "run python3 sdk/python/scripts/gen.py"


def test_every_spec_tool_has_typed_methods() -> None:
    names = {t["name"] for t in SPEC["operator"]["tools"]}
    assert names == set(TOOLS)
    for t in SPEC["operator"]["tools"]:
        name = t["name"]
        for cls in (AsyncTools, jg.Operator, SyncTools, jg.SyncOperator):
            assert callable(getattr(cls, name, None)), f"{cls.__name__}.{name}"
        assert getattr(jg.Operator, name) is getattr(AsyncTools, name), f"{name} is shadowed"
        assert getattr(jg.SyncOperator, name) is getattr(SyncTools, name), f"{name} is shadowed"
        assert inspect.iscoroutinefunction(getattr(jg.Operator, name))
        params = inspect.signature(getattr(jg.Operator, name)).parameters
        props = t["inputSchema"].get("properties", {})
        wire = TOOLS[name][2]
        assert set(wire.values()) == set(props)
        assert set(params) - {"self"} == set(wire)
        for req in t["inputSchema"].get("required", []):
            py = [k for k, w in wire.items() if w == req][0]
            assert params[py].default is inspect.Parameter.empty, f"{name}.{req}"
        assert TOOLS[name][0] == (t["result"]["content"] == "json")
        assert getattr(jg.Operator, name).__doc__.startswith(t["description"][:30])


class FakeStream(jg.ByteStream):
    """Answers JSON-RPC like the operator server: tools echo arguments."""

    def __init__(self) -> None:
        self.q: asyncio.Queue[bytes] = asyncio.Queue()
        self.sent: list = []

    async def write(self, data: bytes) -> None:
        for line in data.splitlines():
            m = json.loads(line)
            self.sent.append(m)
            if "id" not in m:
                continue
            if m["method"] == "initialize":
                r = {"protocolVersion": "2025-06-18", "serverInfo": {"name": "jonggrang-operator"}}
            elif m["method"] == "tools/call":
                p = m["params"]
                if p["name"] == "events_wait":
                    a = p["arguments"]
                    n = int(a.get("cursor", "c0")[1:])
                    body = {"cursor": f"c{n + 1}", "events": [{"kind": "task.added", "n": n}],
                            "args": a}
                    if n == 0:
                        body["reset"] = True
                    r = {"content": [{"type": "text", "text": json.dumps(body)}]}
                elif p["name"] == "task_add":
                    r = {"content": [{"type": "text", "text": "refused x"}], "isError": True}
                else:
                    text = json.dumps(p["arguments"])
                    r = {"content": [{"type": "text", "text": text}], "isError": False}
            else:
                err = {"code": -32601, "message": "method not found"}
                await self.q.put(json.dumps({"jsonrpc": "2.0", "id": m["id"], "error": err}).encode() + b"\n")
                continue
            # Split the answer to check reassembly across reads.
            b = json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}).encode() + b"\n"
            await self.q.put(b[:7])
            await self.q.put(b[7:])

    async def read(self) -> bytes:
        return await self.q.get()

    async def close(self) -> None:
        await self.q.put(b"")


def test_operator_over_a_fake_stream() -> None:
    async def run() -> None:
        s = FakeStream()
        op = await jg.Operator.start(s)
        assert op.server_info["name"] == "jonggrang-operator"
        assert s.sent[1] == {"jsonrpc": "2.0", "method": "notifications/initialized"}
        p = op.with_project("demo")
        got = await p.team_get(global_=True)
        assert got == {"global": True, "project": "demo"}
        assert await p.team_status(project="other") == {"project": "other"}
        res = await asyncio.gather(*(op.projects_list() for _ in range(10)))
        assert res == [{}] * 10
        with pytest.raises(jg.ToolError, match="refused x"):
            await op.task_add("t")
        with pytest.raises(jg.RpcError):
            await op.request("nope")
        evs = []
        async for ev in p.events(kinds=["task"], timeout=1):
            evs.append(ev)
            if len(evs) == 3:
                break
        assert [e["kind"] for e in evs] == ["reset", "task.added", "task.added"]
        assert p.cursor == "c2"
        last = [m for m in s.sent if m.get("params", {}).get("name") == "events_wait"][-1]
        assert last["params"]["arguments"] == {
            "timeout": 1, "cursor": "c1", "kinds": ["task"], "project": "demo"}
        await op.close()
        with pytest.raises(jg.Closed):
            await op.projects_list()

    asyncio.run(run())


# --- keys and hosts ---


def test_file_store(tmp_path: Path) -> None:
    d = tmp_path / "dev"
    a = jg.FileStore(d).load_or_create_key()
    assert stat.S_IMODE((d / "device.key").stat().st_mode) == 0o600
    assert jg.FileStore(d).load_or_create_key().device_id == a.device_id
    assert len(a.device_id) == 64 and a.device_id not in repr(a.seed)
    assert a.seed.hex() not in repr(a)
    st = jg.FileStore(d)
    m = jg.Machine(name="box", id="ab" * 32, ticket="127.0.0.1:7394", mode="control")
    st.save_machine(m)
    assert st.machine("box") == m and st.machine("ababab") == m
    data = json.loads((d / "machines.json").read_text())
    assert data["machines"][0]["transport"] == "lite" and "expires" not in data["machines"][0]
    assert stat.S_IMODE((d / "machines.json").stat().st_mode) == 0o600
    st.remove_machine("box")
    assert st.machines() == []
    os.chmod(d / "device.key", 0o644)
    with pytest.raises(jg.InvalidError, match="readable"):
        jg.FileStore(d).load_or_create_key()


def test_lite_addr() -> None:
    assert str(jg.LiteAddr.parse("192.168.1.5")) == "192.168.1.5:7394"
    assert str(jg.LiteAddr.parse("tcp://h:9")) == "h:9"
    w = jg.LiteAddr.parse("ws://10.0.0.2:9000")
    assert w.is_websocket and str(w) == "ws://10.0.0.2:9000/jonggrang-lite/1"
    assert str(jg.LiteAddr.parse("[::1]:80")) == "[::1]:80"
    for bad in ("", "http://x", "a/b"):
        with pytest.raises(jg.InvalidError):
            jg.LiteAddr.parse(bad)


def test_close_codes_map_to_errors() -> None:
    c = jg.classify_close
    assert isinstance(c(1, "not paired"), jg.NotPaired)
    assert isinstance(c(1, "the term stream needs mode control or full"), jg.ModeTooLow)
    assert isinstance(c(1, "unknown stream kind"), jg.VersionMismatch)
    assert isinstance(c(1, "the ssh stream is off"), jg.Refused)
    assert isinstance(c(2, "revoked"), jg.Revoked)
    assert isinstance(c(3, "mode"), jg.ModeChanged) and c(3, "").retryable
    assert isinstance(c(4, "bye"), jg.HostStopped)
    assert isinstance(c(0, ""), jg.Closed)
    assert not c(2, "x").retryable


PAIR_VECTORS = json.loads((REPO / "docs/api/pair-uri-vectors.json").read_text())


@pytest.mark.parametrize("case", PAIR_VECTORS["valid"], ids=lambda c: c["about"])
def test_pair_uri_valid_vectors(case):
    w = case["want"]
    if w["transport"] == "iroh":
        if "addr=" not in case["uri"] and "ws=" not in case["uri"]:
            with pytest.raises(jg.InvalidError, match="needs an iroh client"):
                jg.parse_pair_uri(case["uri"])
            return
        u = jg.parse_pair_uri(case["uri"])
        assert (u.transport, u.ticket) == ("iroh", w["ticket"])
        return
    u = jg.parse_pair_uri(case["uri"])
    assert u.transport == "lite"
    assert (u.host, u.addrs, u.ws, u.code) == (w["host"], w["addrs"], w["ws"], w["code"])
    assert (u.mode, u.name, u.expires) == (w["mode"], w["name"], w["expires"])
    for a in u.addrs + u.ws:
        jg.LiteAddr.parse(a)


@pytest.mark.parametrize("case", PAIR_VECTORS["invalid"], ids=lambda c: c["about"])
def test_pair_uri_invalid_vectors(case):
    with pytest.raises(jg.InvalidError) as e:
        jg.parse_pair_uri(case["uri"])
    assert "needs an iroh client" not in str(e.value)


def test_pair_from_uri_tries_every_address():
    host = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c"
    uri = f"jonggrang://pair?v=1&lite=1&host={host}&addr=127.0.0.1:1&addr=127.0.0.1:2&code=A"
    c = jg.Client(jg.MemoryStore())
    with pytest.raises(jg.Unreachable, match="127.0.0.1:2"):
        asyncio.run(c.pair_from_uri(uri, "t"))


# --- op-connection-info mirror: codes, grant, confirms, pair progress, lite addrs ---

TICKET = PAIR_VECTORS["valid"][0]["want"]["ticket"]
TICKET_HOST = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c"


class ServeStream(jg.ByteStream):
    """The far side is ``serve(msg, push)``, called per JSON line."""

    def __init__(self, serve):
        self.serve = serve
        self.q: "asyncio.Queue[bytes]" = asyncio.Queue()
        self.buf = b""

    async def write(self, data: bytes) -> None:
        self.buf += data
        while b"\n" in self.buf:
            line, self.buf = self.buf.split(b"\n", 1)
            self.serve(json.loads(line), lambda o: self.q.put_nowait(json.dumps(o).encode() + b"\n"))

    async def read(self) -> bytes:
        return await self.q.get()

    async def close(self) -> None:
        self.q.put_nowait(b"")


def test_error_codes_and_new_mode():
    c = jg.classify_close
    e = c(3, "mode changed by the host; reconnect; mode=read-only")
    assert e.error_code == "mode_changed" and e.new_mode == "read-only"
    assert c(3, "mode changed by the host; reconnect").new_mode is None
    assert c(2, "x").error_code == "revoked"
    from jonggrang_sdk.errors import tool_error

    t = tool_error("task_get", "no task x", "not_found")
    assert isinstance(t, jg.ToolError) and t.code == "not_found" == t.error_code
    assert tool_error("x", "y").error_code == "failed"
    m = tool_error("x", "y", "mode")
    assert isinstance(m, jg.ModeTooLow) and m.error_code == "mode" and m.code == "mode"
    assert jg.Cancelled("c").error_code == "cancelled"
    assert jg.Unreachable("u").error_code == "unreachable"


def test_host_codes_from_data_code_and_older_hosts():
    from jonggrang_sdk.errors import tool_error

    spec = json.loads((REPO / "docs/api/jonggrang-api.json").read_text())
    assert list(jg.HOST_CODES) == spec["operator"]["error_codes"]["enum"]
    t = tool_error("task_get", "no project b", "project_not_found", "not_found")
    assert t.code == "not_found" == t.error_code and t.detail == "project_not_found"
    for d, want in [
        ("out_of_scope", "refused"),
        ("bad_argument", "invalid_args"),
        ("failed", "internal"),
        ("rate_limited", "busy"),
        ("confirm_nobody", "confirm_nobody"),
    ]:
        e = tool_error("t", "x", d)
        assert e.error_code == want and e.code in jg.HOST_CODES, d
    assert isinstance(tool_error("t", "x", None, "mode"), jg.ModeTooLow)
    c = tool_error("session_create", "session dev already exists", "failed", "conflict")
    assert c.code == "conflict" and str(c) == "session_create: session dev already exists"
    r = jg.RpcError(-32601, "method not found: x", "not_found")
    assert r.code == -32601 and r.error_code == "not_found"
    assert jg.RpcError(-32601, "method not found: x").error_code == "rpc"


def test_operator_grant_codes_and_confirm_pending():
    def serve(m, push):
        if m.get("method") == "initialize":
            push({"jsonrpc": "2.0", "id": m["id"], "result": {
                "protocolVersion": m["params"]["protocolVersion"],
                "serverInfo": {"name": "jonggrang-operator"},
                "jonggrang": {"mode": "control", "session": "s", "confirm_timeout": 60}}})
        elif m.get("method") == "tools/call":
            push({"jsonrpc": "2.0", "method": jg.CONFIRM_PENDING,
                  "params": {"id": "c1", "request": m["id"], "tool": "pane_send", "why": "w", "secs": 60}})
            push({"jsonrpc": "2.0", "id": m["id"], "result": {
                "content": [{"type": "text", "text": "pane_send refused: denied by the user"}],
                "isError": True,
                "jonggrang": {"code": "confirm_denied", "confirm": {"id": "c1", "outcome": "denied"}}}})

    async def go():
        op = await jg.Operator.start(ServeStream(serve))
        assert op.mode == "control" and op.grant["confirm_timeout"] == 60
        seen = []
        off = op.on_confirm_pending(seen.append)
        with pytest.raises(jg.ToolError) as e:
            await op.call("pane_send", {"pane": "1"})
        assert e.value.code == "confirm_denied"
        assert [c["id"] for c in seen] == ["c1"]
        off()
        raw = await op.call_raw("pane_send", {})
        assert raw["jonggrang"]["confirm"]["id"] == "c1" and len(seen) == 1
        await op.close()

    asyncio.run(go())


def test_operator_from_older_host_has_no_grant():
    def serve(m, push):
        if m.get("method") == "initialize":
            push({"jsonrpc": "2.0", "id": m["id"], "result": {
                "protocolVersion": m["params"]["protocolVersion"], "serverInfo": {"name": "old"}}})
        elif m.get("method") == "tools/call":
            push({"jsonrpc": "2.0", "id": m["id"], "result": {
                "content": [{"type": "text", "text": "nope"}], "isError": True}})

    async def go():
        op = await jg.Operator.start(ServeStream(serve))
        assert op.grant is None and op.mode is None
        with pytest.raises(jg.ToolError) as e:
            await op.call("task_get", {"id": "x"})
        assert e.value.code is None and e.value.error_code == "failed"
        await op.close()

    asyncio.run(go())


def test_iroh_uri_with_lite_addrs():
    assert jg.ticket_host_id(TICKET) == TICKET_HOST
    with pytest.raises(jg.InvalidError):
        jg.ticket_host_id("jgt1!!")
    u = jg.parse_pair_uri(
        f"jonggrang://pair?v=1&ticket={TICKET}&addr=127.0.0.1:1"
        "&ws=ws://127.0.0.1:2/jonggrang-lite/1&code=A"
    )
    assert (u.transport, u.ticket, u.host) == ("iroh", TICKET, TICKET_HOST)
    assert u.addrs == ["127.0.0.1:1"] and u.ws == ["ws://127.0.0.1:2/jonggrang-lite/1"]
    h = "ab" * 32
    assert jg.parse_pair_uri(f"jonggrang://pair?v=1&ticket={TICKET}&host={h}&addr=1.2.3.4&code=A").host == h
    with pytest.raises(jg.InvalidError, match="needs an iroh client"):
        jg.parse_pair_uri(f"jonggrang://pair?v=1&ticket={TICKET}&code=A")
    states = []
    c = jg.Client(jg.MemoryStore())
    with pytest.raises(jg.Unreachable):
        asyncio.run(c.pair_from_uri(
            f"jonggrang://pair?v=1&ticket={TICKET}&addr=127.0.0.1:1&addr=127.0.0.1:2&code=A",
            "t", on_progress=lambda s, d: states.append((s, d))))
    assert states == [("connecting", "127.0.0.1:1"), ("connecting", "127.0.0.1:2")]


def test_pair_cancel_and_machine_lite_roundtrip(tmp_path):
    c = jg.Client(jg.MemoryStore())

    async def go():
        ev = asyncio.Event()
        ev.set()
        await c.pair_lite("127.0.0.1:1", TICKET_HOST, "A", "n", cancel=ev)

    with pytest.raises(jg.Cancelled):
        asyncio.run(go())
    m = jg.Machine(name="m", id=TICKET_HOST, ticket=TICKET, mode="control",
                   transport="iroh", lite=["127.0.0.1:7", "ws://127.0.0.1:8/jonggrang-lite/1"])
    s = jg.FileStore(tmp_path / "d")
    s.save_machine(m)
    got = s.machine("m")
    assert got.lite == m.lite and got.lite_addrs == m.lite
    assert "lite" not in jg.Machine(name="x", id=TICKET_HOST, ticket="1.2.3.4:5", mode="control").to_json()
    assert jg.Machine.from_json({"name": "o", "id": TICKET_HOST, "ticket": TICKET, "mode": "full"}).lite == []
    with pytest.raises(jg.InvalidError, match="lite only"):
        asyncio.run(c.operator(jg.Machine(name="o", id=TICKET_HOST, ticket=TICKET, mode="full", transport="iroh")))


# --- the operator over stdio (a fake `jonggrang mcp --operator`) ---

FAKE = Path(__file__).resolve().parent / "fake_operator.py"


class Fake:
    def __init__(self, tmp: Path, *flags: str) -> None:
        self.log = tmp / "log"
        self.flags = list(flags)

    def read(self) -> list:
        if not self.log.exists():
            return []
        return [json.loads(l) for l in self.log.read_text().splitlines() if l]

    async def open(self, **kw):
        kw.setdefault("kill_after", 0.3)
        return await jg.spawn_operator(
            sys.executable, [str(FAKE), "mcp", "--operator", "--log", str(self.log), *self.flags], **kw)

    async def until(self, f, secs: float = 3.0) -> bool:
        end = asyncio.get_running_loop().time() + secs
        while asyncio.get_running_loop().time() < end:
            if f(self.read()):
                return True
            await asyncio.sleep(0.02)
        return f(self.read())


def test_operator_args() -> None:
    assert jg.operator_args() == ["mcp", "--operator"]
    assert jg.operator_args("read-only", "s", ["/a", "/b"], ["x"], "/r") == [
        "mcp", "--operator", "--mode", "read-only", "--session", "s", "--project", "/a",
        "--project", "/b", "--allow-session", "x", "--root", "/r"]


def test_stdio_initialize_push_and_out_of_order(tmp_path: Path) -> None:
    async def run() -> None:
        f = Fake(tmp_path)
        async with await f.open() as op:
            assert op.mode == "read-only"
            assert op.push_events and op.pane_streams
            init = [m for m in f.read() if m.get("method") == "initialize"][0]
            assert init["params"]["capabilities"] == {"experimental": {"jonggrang/events": {}}}
            order: list = []

            async def call(name: str) -> None:
                order.append(await op.call(name))

            await asyncio.gather(call("slow"), call("team_status"))
            assert order == ['{"ok": true}', '"slow"']
        async with await f.open(push=False) as op:
            assert not op.push_events

    asyncio.run(run())


def test_stdio_pushed_events_and_unsubscribe(tmp_path: Path) -> None:
    async def run() -> None:
        f = Fake(tmp_path)
        async with await f.open() as base:
            op = base.with_project("/p")
            got = []
            evs = op.events(kinds=["task", "review"], cursor="old")
            async for ev in evs:
                got.append(ev["kind"])
                if len(got) == 4:
                    break
            await evs.aclose()
            assert got == ["reset", "task.added", "task.done", "review.approved"]
            assert op.cursor == "c3"
            sub = [m for m in f.read() if m.get("method") == "events/subscribe"][0]["params"]
            assert {k: v for k, v in sub.items() if k != "subscription"} == {
                "cursor": "old", "kinds": ["task", "review"], "project": "/p"}
            assert await f.until(lambda log: any(
                m.get("method") == "events/unsubscribe" and m["params"]["subscription"] == sub["subscription"]
                for m in log))

    asyncio.run(run())


def test_stdio_cancelled_long_poll_notifies(tmp_path: Path) -> None:
    async def run() -> None:
        f = Fake(tmp_path)
        async with await f.open(push=False) as op:
            t = asyncio.ensure_future(op.call("events_wait", {"timeout": 30}))
            assert await f.until(lambda log: any((m.get("params") or {}).get("name") == "events_wait" for m in log))
            t.cancel()
            with pytest.raises(asyncio.CancelledError):
                await t
            rid = [m for m in f.read() if (m.get("params") or {}).get("name") == "events_wait"][0]["id"]
            assert await f.until(lambda log: any(
                m.get("method") == "notifications/cancelled" and m["params"]["requestId"] == rid for m in log))

    asyncio.run(run())


def test_stdio_pane_streams(tmp_path: Path) -> None:
    async def run() -> None:
        f = Fake(tmp_path)
        async with await f.open() as op:
            s = await op.pane_stream("w1:p2", scrollback_lines=50)
            assert s.pane == "w1:p2"
            evs = [ev async for ev in s]
            assert evs[0].kind == "snapshot" and evs[0].snapshot["screen"] == "$ "
            assert (evs[0].cols, evs[0].snapshot["scrollback_lines"]) == (80, 50)
            assert evs[1:] == [jg.PaneEvent("data", data=b"hi\r\n"), jg.PaneEvent("resize", cols=100, rows=30),
                               jg.PaneEvent("exit")]
            assert await s.next() is None

            lag = [ev.kind async for ev in await op.pane_stream("w1:lag")]
            assert lag == ["snapshot", "data", "resize", "lagged"]

            kinds = []
            with pytest.raises(jg.Refused, match="candi went away"):
                async for ev in await op.pane_stream("w1:err"):
                    kinds.append(ev.kind)
            assert kinds == ["snapshot", "data", "resize"]

            with pytest.raises(jg.RpcError):
                await op.pane_stream("nope")
            assert not any(m.get("method") == "pane/unsubscribe" for m in f.read())

            async with await op.pane_stream("w1:live") as live:
                assert (await live.next()).kind == "snapshot"
            assert await f.until(lambda log: any(
                m.get("method") == "pane/unsubscribe" and m["params"]["stream"] == live.stream for m in log))

            s2 = await op.pane_stream("w1:live")
            for _ in range(3):
                await s2.next()
        with pytest.raises(jg.Closed):
            await s2.next()

    asyncio.run(run())


def test_stdio_close_kills_stubborn_child_and_reports_failures(tmp_path: Path) -> None:
    async def run() -> None:
        f = Fake(tmp_path, "--stubborn")
        op = await f.open()
        pid = f.read()[0]["pid"]
        await op.close()
        assert await f.until(lambda log: any(m.get("eof") for m in log))
        with pytest.raises(OSError):
            os.kill(pid, 0)
        with pytest.raises(jg.Closed):
            await op.keepalive()

        bad = Fake(tmp_path, "--fail")
        with pytest.raises(jg.Closed, match=r"exit status 3.*no such project"):
            await bad.open()
        with pytest.raises(jg.Unreachable, match="not found"):
            await jg.spawn_operator("/nonexistent/jonggrang")

    asyncio.run(run())


def test_decode_pane_output() -> None:
    assert jg.decode_pane_output({"kind": "resize", "cols": 1, "rows": 2}) == jg.PaneEvent("resize", cols=1, rows=2)
    assert jg.decode_pane_output({"kind": "new"}) is None
    assert isinstance(jg.decode_pane_output({"kind": "snapshot"}), jg.ProtocolError)
    assert isinstance(jg.decode_pane_output({"kind": "error", "message": "x"}), jg.Refused)


# --- typed results ---

RECORDED = json.loads((REPO / "crates/jonggrang-sdk/tests/data/typed_results.json").read_text())


class RecordedStream(FakeStream):
    """Answers each tools/call with the tool's recorded result."""

    async def write(self, data: bytes) -> None:
        for line in data.splitlines():
            m = json.loads(line)
            self.sent.append(m)
            if "id" not in m:
                continue
            if m["method"] == "initialize":
                r = {"protocolVersion": "2025-06-18", "serverInfo": {"name": "jonggrang-operator"}}
            else:
                text = json.dumps(RECORDED[m["params"]["name"]])
                r = {"content": [{"type": "text", "text": text}], "isError": False}
            await self.q.put(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}).encode() + b"\n")


def fits(v: object, hint: object, at: str) -> None:
    """`v` fits the TypedDict / typing hint `hint` (keys and types)."""
    import typing

    origin = typing.get_origin(hint)
    if origin is typing.Union:
        errs = []
        for h in typing.get_args(hint):
            try:
                fits(v, h, at)
                return
            except AssertionError as e:
                errs.append(str(e))
        raise AssertionError(f"{at}: {v!r} fits none of {hint}: {errs}")
    if hint is type(None):
        assert v is None, f"{at}: {v!r} is not None"
    elif origin in (list, List):
        assert isinstance(v, list), f"{at}: {v!r} is not a list"
        for i, x in enumerate(v):
            fits(x, typing.get_args(hint)[0], f"{at}[{i}]")
    elif isinstance(hint, type) and issubclass(hint, dict) and hasattr(hint, "__required_keys__"):
        assert isinstance(v, dict), f"{at}: {v!r} is not a dict"
        for k in hint.__required_keys__:
            assert k in v, f"{at}: missing {k}"
        hints = typing.get_type_hints(hint)
        for k, x in v.items():
            if k in hints:
                fits(x, hints[k], f"{at}.{k}")
    elif hint is int:
        assert isinstance(v, int) and not isinstance(v, bool), f"{at}: {v!r} is not int"
    elif hint is Any:
        pass
    else:
        assert isinstance(v, hint), f"{at}: {v!r} is not {hint}"  # type: ignore[arg-type]


def test_typed_results_decode_recorded_responses() -> None:
    import typing

    from jonggrang_sdk import _tools

    typed = {t["name"]: t["result"]["schema"]["title"] for t in SPEC["operator"]["tools"]
             if t["result"].get("schema")}
    assert typed == _tools.RESULT_TYPES
    assert len(typed) == 13

    async def run() -> None:
        op = await jg.Operator.start(RecordedStream())
        for name, title in typed.items():
            cls = getattr(jg, title)
            assert typing.get_type_hints(getattr(AsyncTools, name))["return"] is cls, name
            sig = inspect.signature(getattr(op, name))
            req = {k: "x" for k, p in sig.parameters.items() if p.default is inspect.Parameter.empty}
            got = await getattr(op, name)(**req)
            fits(got, cls, name)
            spec_t = [t for t in SPEC["operator"]["tools"] if t["name"] == name][0]
            fits(spec_t["result"]["example"], cls, f"{name} example")
        st = await op.git_status()
        assert st["staged"][0]["from"] == "src/a.txt" and st["branch"] is None
        h = await op.host_info()
        assert h["uptime_secs"] is None and h["harnesses"][1]["logged_in"] == "unknown"
        m = await op.session_move("work")
        assert m["moved"] == "started"
        await op.close()

    asyncio.run(run())
    # The checker catches a missing key and a wrong type.
    with pytest.raises(AssertionError, match="missing"):
        fits({"pattern": "x"}, jg.GrepResult, "$")
    with pytest.raises(AssertionError, match="line"):
        fits({"pattern": "x", "path": "", "truncated": False,
              "matches": [{"path": "a", "line": "1", "text": ""}]}, jg.GrepResult, "$")
