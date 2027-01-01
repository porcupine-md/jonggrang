"""Against a real host: the tunnel daemon in-process in
crates/jg-tunnel/examples/lite_host.rs (agents may not run `jonggrang
tunnel up`), with the real `jonggrang mcp --operator` as its operator server,
over lite TCP and WebSocket. Everything runs in a sandbox HOME/XDG and a
temporary project: never the user's config, tunnel dir or candi session."""

from __future__ import annotations

import asyncio
import json
import os
import queue
import subprocess
import threading
from pathlib import Path
from typing import Any, Dict, Iterator

import pytest

import jonggrang_sdk as jg

REPO = Path(__file__).resolve().parents[3]
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", REPO / "target"))
JONGGRANG = TARGET / "debug" / "jonggrang"
HOST = TARGET / "debug" / "examples" / "lite_host"


def sandbox_env(root: Path) -> Dict[str, str]:
    """The environment without agent identity or candi session, with HOME
    and XDG dirs under ``root``."""
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("JG_", "CANDI_", "HERDR_", "XDG_")) and k != "HOME"
    }
    for k, sub in (
        ("HOME", "home"),
        ("XDG_CONFIG_HOME", "home/.config"),
        ("XDG_DATA_HOME", "home/.local/share"),
        ("XDG_STATE_HOME", "home/.local/state"),
        ("XDG_CACHE_HOME", "home/.cache"),
        ("XDG_RUNTIME_DIR", "run"),
    ):
        p = root / sub
        p.mkdir(parents=True, exist_ok=True, mode=0o700)
        env[k] = str(p)
    return env


class Host:
    def __init__(self, root: Path) -> None:
        self.env = sandbox_env(root)
        self.project = root / "demo"
        self.project.mkdir()
        run = lambda *a: subprocess.run(a, cwd=self.project, env=self.env, check=True,
                                        capture_output=True)
        run("git", "init", "-q")
        run("git", "-c", "user.email=t@example.invalid", "-c", "user.name=t",
            "commit", "-q", "--allow-empty", "-m", "init")
        (self.project / ".jonggrang").mkdir()
        self.proc = subprocess.Popen(
            [str(HOST), "--dir", str(root / "tunnel"), "--exe", str(JONGGRANG),
             "--project", str(self.project)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=self.env, text=True,
        )
        self.lines: "queue.Queue[Dict[str, Any]]" = queue.Queue()
        threading.Thread(target=self._pump, daemon=True).start()
        ready = self.next()
        assert ready["event"] == "ready", ready
        self.addr = ready["addr"]
        self.host_id = ready["host_id"]

    def _pump(self) -> None:
        assert self.proc.stdout is not None
        for line in self.proc.stdout:
            self.lines.put(json.loads(line))

    def next(self, timeout: float = 60) -> Dict[str, Any]:
        return self.lines.get(timeout=timeout)

    def cmd(self, line: str) -> Dict[str, Any]:
        assert self.proc.stdin is not None
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()
        return self.next()

    def stop(self) -> None:
        assert self.proc.stdin is not None
        try:
            self.proc.stdin.write("quit\n")
            self.proc.stdin.close()
        except OSError:
            pass
        try:
            self.proc.wait(10)
        except subprocess.TimeoutExpired:
            self.proc.kill()


@pytest.fixture(scope="module")
def host(tmp_path_factory: pytest.TempPathFactory) -> Iterator[Host]:
    if not JONGGRANG.exists():
        pytest.fail(f"{JONGGRANG} missing: cargo build -p jg-cli")
    subprocess.run(
        ["cargo", "build", "-q", "-p", "jg-tunnel", "--example", "lite_host"],
        cwd=REPO, check=True,
    )
    h = Host(tmp_path_factory.mktemp("host"))
    yield h
    h.stop()


def pair(host: Host, client: jg.Client, mode: str, addr: str) -> jg.Machine:
    offer = host.cmd(f"pair {mode}")
    assert offer["event"] == "offer", offer
    code = offer["code"].replace("-", " ").lower()  # any case, spaces ok

    states: list = []

    async def go() -> jg.Machine:
        return await client.pair_lite(
            addr, host.host_id, code, f"py {mode}",
            on_progress=lambda s, d: states.append((s, d)),
        )

    m = asyncio.run(go())
    assert [s for s, _ in states] == ["connecting", "waiting_for_approval", "approved"]
    assert states[-1][1] == mode
    ev = host.next()
    assert ev["event"] == "approved" and ev["name"] == f"py {mode}", ev
    assert ev["device"] == client.device_id
    assert m.mode == mode and m.is_lite and m.id == host.host_id
    return m


def test_control_device_over_tcp(host: Host, tmp_path: Path) -> None:
    c = jg.Client.from_dir(str(tmp_path / "dev"), name="py-test")
    m = pair(host, c, "control", host.addr)
    assert jg.FileStore(tmp_path / "dev").machine(m.name).ticket == host.addr

    async def go() -> None:
        async with await c.operator(m.name) as op:
            assert op.server_info["name"] == "jonggrang-operator"
            assert op.mode == "control" and op.grant is not None
            info = await op.host_info()
            assert isinstance(info, dict), info
            await op.keepalive()
            names = {t["name"] for t in await op.tools_list()}
            assert {"task_add", "team_status", "events_wait"} <= names
            projects = await op.projects_list()
            # The registry of opened projects is empty in the sandbox HOME.
            assert isinstance(projects["projects"], list), projects
            # Ten calls at once on one stream, matched by id.
            many = await asyncio.gather(*(op.projects_list() for _ in range(10)))
            assert all(x == many[0] for x in many)
            status = await op.team_status()
            assert isinstance(status, dict), status
            out = await op.task_add("Python SDK task", id="py-sdk", goal="from the SDK",
                                    paths=["src/**"], accept="true")
            assert "py-sdk" in out
            got = await op.call("task_get", {"id": "py-sdk"})
            assert "Python SDK task" in got
            listed = await op.task_list()
            assert "py-sdk" in json.dumps(listed)
            # events_wait needs candi, which the sandbox does not run: a
            # tool error with the host's reason, not a broken stream.
            with pytest.raises(jg.ToolError, match="candi"):
                await op.events_wait(timeout=0)
            await op.keepalive()
            with pytest.raises(jg.ToolError) as e:
                await op.call("no_such_tool")
            assert e.value.code == "not_found" == e.value.error_code
            assert e.value.detail == "unknown_tool"

    asyncio.run(go())

    # The same host stored as an iroh machine with lite addresses: reached
    # over them, past an unreachable one.
    im = jg.Machine(name="as-iroh", id=m.id, ticket="jgt1x", mode=m.mode,
                    transport="iroh", lite=["127.0.0.1:1", host.addr])

    async def via_lite() -> None:
        async with await c.operator(im) as op:
            await op.keepalive()

    asyncio.run(via_lite())


def test_read_only_device_over_websocket(host: Host, tmp_path: Path) -> None:
    c = jg.Client(jg.MemoryStore())
    m = pair(host, c, "read-only", f"ws://{host.addr}")
    assert m.ticket.startswith("ws://")

    async def go() -> None:
        op = await c.operator(m)
        names = {t["name"] for t in await op.tools_list()}
        assert "projects_list" in names and "task_add" not in names
        assert "projects" in await op.projects_list()
        with pytest.raises(jg.ModeTooLow, match="read-only mode"):
            await op.task_add("nope")
        await op.close()

    asyncio.run(go())


def test_sync_client_and_mode_change_and_revoke(host: Host, tmp_path: Path) -> None:
    c = jg.SyncClient.from_dir(str(tmp_path / "dev"))
    offer = host.cmd("pair full")
    m = c.pair_lite(host.addr, host.host_id, offer["code"], "py sync")
    assert host.next()["event"] == "approved"
    op = c.operator(m.name)
    assert op.mode == "full"
    assert "projects" in op.projects_list()
    assert host.cmd(f"mode {c.device_id} read-only")["event"] == "ok"
    with pytest.raises(jg.ModeChanged) as mc:
        op.projects_list()
    assert mc.value.new_mode == "read-only" and mc.value.error_code == "mode_changed"
    op = c.operator(m.name)
    assert "task_add" not in {t["name"] for t in op.tools_list()}
    assert host.cmd(f"revoke {c.device_id}")["event"] == "ok"
    with pytest.raises(jg.Revoked):
        op.projects_list()
    with pytest.raises(jg.NotPaired):
        c.operator(m.name)
    c.close()


def test_pairing_refusals(host: Host) -> None:
    c = jg.Client()
    offer = host.cmd("pair control deny")

    async def go(code: str) -> None:
        await c.pair_lite(host.addr, host.host_id, code, "denied one")

    states: list = []

    async def go_progress(code: str) -> None:
        await c.pair_lite(host.addr, host.host_id, code, "denied one",
                          on_progress=lambda s, d: states.append(s))

    with pytest.raises(jg.PairRefused, match="denied"):
        asyncio.run(go_progress(offer["code"]))
    assert states == ["connecting", "waiting_for_approval", "denied"]
    assert host.next()["event"] == "denied"
    with pytest.raises(jg.PairRefused):
        asyncio.run(go(offer["code"]))  # used once already
    # An unpaired device's operator stream is refused.
    with pytest.raises(jg.NotPaired):
        asyncio.run(c.operator_lite(host.addr, host.host_id))
