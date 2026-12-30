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
        with pytest.raises(jg.InvalidError, match="needs an iroh client"):
            jg.parse_pair_uri(case["uri"])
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
