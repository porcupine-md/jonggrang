"""The operator stream: JSON-RPC 2.0 lines (MCP over stdio framing) over a
:class:`~jonggrang_sdk.transport.ByteStream`, with calls multiplexed by id."""

from __future__ import annotations

import asyncio
import copy
import itertools
import json
from typing import Any, AsyncIterator, Callable, Dict, List, Optional, Sequence

from ._tools import AsyncTools
from .errors import Closed, JonggrangError, ProtocolError, RpcError, tool_error
from .protocol import MAX_LINE_BYTES, MCP_PROTOCOL_VERSIONS
from .transport import ByteStream

__version__ = "0.50.0"

#: The notification an operator server sends when a call starts waiting for
#: the host user's confirm (control mode).
CONFIRM_PENDING = "notifications/jonggrang/confirm_pending"


class Operator(AsyncTools):
    """An initialised operator stream. Every spec tool is a typed ``async``
    method (generated, see :class:`AsyncTools`); :meth:`call` reaches any
    tool by name, including ones newer than this SDK.

    Several calls may run at once on one stream (``asyncio.gather``).
    """

    def __init__(self, stream: ByteStream) -> None:
        self._stream = stream
        self._ids = itertools.count(1)
        self._pending: Dict[int, "asyncio.Future[Any]"] = {}
        self._closed: Optional[JonggrangError] = None
        self._reader: Optional["asyncio.Task[None]"] = None
        self._project: Optional[str] = None
        self.server_info: Dict[str, Any] = {}
        self.protocol_version = ""
        self.instructions = ""
        #: What the host granted: the ``jonggrang`` block of the
        #: ``initialize`` result (``mode``, ``session``, ``projects``,
        #: ``sessions``, ``candi_call``, ``confirm_timeout``, ``device``);
        #: ``None`` from an older host that does not say.
        self.grant: Optional[Dict[str, Any]] = None
        self._confirm_listeners: List[Callable[[Dict[str, Any]], None]] = []

    # --- lifecycle ---

    @classmethod
    async def start(
        cls, stream: ByteStream, client_name: str = "jonggrang-sdk-python"
    ) -> "Operator":
        """Starts the reader, sends ``initialize`` and
        ``notifications/initialized``."""
        op = cls(stream)
        op._reader = asyncio.ensure_future(op._read_loop())
        try:
            r = await op.request(
                "initialize",
                {
                    "protocolVersion": MCP_PROTOCOL_VERSIONS[0],
                    "capabilities": {},
                    "clientInfo": {"name": client_name, "version": __version__},
                },
            )
            op.server_info = r.get("serverInfo") or {}
            op.protocol_version = r.get("protocolVersion", "")
            op.instructions = r.get("instructions", "")
            g = r.get("jonggrang")
            op.grant = g if isinstance(g, dict) else None
            await op.send_notification("notifications/initialized")
        except BaseException:
            await op.close()
            raise
        return op

    async def close(self) -> None:
        """Closes the stream; pending calls fail with :class:`Closed`."""
        self._fail(Closed("closed by this client"))
        if self._reader is not None:
            self._reader.cancel()
        await self._stream.close()

    async def __aenter__(self) -> "Operator":
        return self

    async def __aexit__(self, *exc: Any) -> None:
        await self.close()

    @property
    def mode(self) -> Optional[str]:
        """The granted mode (``read-only``, ``control``, ``full``), ``None``
        from an older host. After a :class:`~jonggrang_sdk.errors.ModeChanged`
        close its ``new_mode`` has the new one; reconnect to use it."""
        m = (self.grant or {}).get("mode")
        return m if isinstance(m, str) else None

    def on_confirm_pending(
        self, callback: Callable[[Dict[str, Any]], None]
    ) -> Callable[[], None]:
        """Calls ``callback`` with ``{id, request, tool, why, secs}`` whenever
        a call on this stream starts waiting for the host user's confirm
        (control mode; ``id`` is also the id of the host's
        ``host.confirm_pending`` / ``host.confirm_resolved`` events). The call
        itself returns once the user answers: done, or a
        :class:`~jonggrang_sdk.errors.ToolError` with code ``confirm_denied``,
        ``confirm_timeout`` or ``confirm_nobody``. Returns a function that
        unsubscribes."""
        self._confirm_listeners.append(callback)

        def off() -> None:
            if callback in self._confirm_listeners:
                self._confirm_listeners.remove(callback)

        return off

    def with_project(self, project: Optional[str]) -> "Operator":
        """A view on the same stream that passes ``project`` to every tool
        that takes one (unless the call names its own)."""
        view = copy.copy(self)
        view._project = project
        return view

    # --- JSON-RPC ---

    def _fail(self, err: JonggrangError) -> None:
        if self._closed is None:
            self._closed = err
        for f in self._pending.values():
            if not f.done():
                f.set_exception(self._closed)
        self._pending.clear()

    async def _read_loop(self) -> None:
        buf = bytearray()
        try:
            while True:
                chunk = await self._stream.read()
                if not chunk:
                    raise Closed("the host ended the operator stream")
                buf.extend(chunk)
                while True:
                    i = buf.find(b"\n")
                    if i < 0:
                        if len(buf) > MAX_LINE_BYTES * 16:
                            raise ProtocolError("operator line too long")
                        break
                    line, buf = bytes(buf[:i]), buf[i + 1 :]
                    if line.strip():
                        self._dispatch(line)
        except JonggrangError as e:
            self._fail(e)
        except asyncio.CancelledError:
            self._fail(Closed("closed by this client"))
        except Exception as e:  # noqa: BLE001
            self._fail(Closed(f"operator stream failed: {e}"))

    def _dispatch(self, line: bytes) -> None:
        try:
            msg = json.loads(line)
        except ValueError:
            return
        if not isinstance(msg, dict):
            return
        if "id" not in msg:
            p = msg.get("params")
            if msg.get("method") == CONFIRM_PENDING and isinstance(p, dict) and "id" in p:
                for cb in list(self._confirm_listeners):
                    try:
                        cb(p)
                    except Exception:  # noqa: BLE001 - a listener's error is its own
                        pass
            return  # another notification
        f = self._pending.pop(msg["id"], None) if isinstance(msg["id"], int) else None
        if f is None or f.done():
            return
        if "error" in msg:
            e = msg["error"] or {}
            f.set_exception(RpcError(int(e.get("code", 0)), str(e.get("message", ""))))
        else:
            f.set_result(msg.get("result"))

    async def _send(self, msg: Dict[str, Any]) -> None:
        if self._closed is not None:
            raise self._closed
        data = json.dumps(msg, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"
        await self._stream.write(data)

    async def request(
        self, method: str, params: Any = None, timeout: Optional[float] = None
    ) -> Any:
        """One JSON-RPC request; its ``result`` (an :class:`RpcError` for an
        ``error``). ``timeout`` in seconds, ``None`` for none."""
        if self._closed is not None:
            raise self._closed
        rid = next(self._ids)
        fut: "asyncio.Future[Any]" = asyncio.get_running_loop().create_future()
        self._pending[rid] = fut
        msg: Dict[str, Any] = {"jsonrpc": "2.0", "id": rid, "method": method}
        if params is not None:
            msg["params"] = params
        try:
            await self._send(msg)
            if timeout is None:
                return await fut
            return await asyncio.wait_for(fut, timeout)
        except asyncio.TimeoutError:
            raise Closed(f"{method} timed out after {timeout}s") from None
        finally:
            self._pending.pop(rid, None)

    async def send_notification(self, method: str, params: Any = None) -> None:
        msg: Dict[str, Any] = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        await self._send(msg)

    async def ping(self, timeout: Optional[float] = 30.0) -> None:
        """A keepalive round trip."""
        await self.request("ping", timeout=timeout)

    async def tools_list(self) -> List[Dict[str, Any]]:
        """The tools this stream's mode lists (``tools/list``)."""
        r = await self.request("tools/list", {})
        return list(r.get("tools", []))

    # --- tools ---

    async def call_raw(self, name: str, arguments: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        """``tools/call`` without interpretation: the raw result (``content``,
        ``isError``, and the host's ``jonggrang`` extras: ``code`` on a
        refusal, ``confirm`` after a control-mode confirm)."""
        r = await self.request("tools/call", {"name": name, "arguments": arguments or {}})
        if not isinstance(r, dict):
            raise ProtocolError(f"{name}: tools/call result is not an object")
        return r

    async def call(self, name: str, arguments: Optional[Dict[str, Any]] = None) -> str:
        """Calls any tool by name; its result text. ``isError`` raises
        :class:`~jonggrang_sdk.errors.ToolError` (or ``ModeTooLow``) with the
        host's machine-readable ``code``."""
        r = await self.call_raw(name, arguments)
        text = "".join(
            c.get("text", "")
            for c in r.get("content") or []
            if isinstance(c, dict) and c.get("type") == "text"
        )
        if r.get("isError"):
            j = r.get("jonggrang")
            code = j.get("code") if isinstance(j, dict) else None
            raise tool_error(name, text, code if isinstance(code, str) else None)
        return text

    async def call_json(self, name: str, arguments: Optional[Dict[str, Any]] = None) -> Any:
        """:meth:`call`, with the text parsed as JSON."""
        text = await self.call(name, arguments)
        try:
            return json.loads(text)
        except ValueError as e:
            raise ProtocolError(f"{name}: result is not JSON: {e}") from None

    async def _tool(self, name: str, args: Dict[str, Any], is_json: bool, has_project: bool) -> Any:
        args = {k: v for k, v in args.items() if v is not None}
        if has_project and "project" not in args and self._project is not None:
            args["project"] = self._project
        return await (self.call_json if is_json else self.call)(name, args)

    # --- events ---

    async def events(
        self,
        cursor: Optional[str] = None,
        kinds: Optional[Sequence[str]] = None,
        project: Optional[str] = None,
        pane: Optional[str] = None,
        timeout: int = 30,
        session: Optional[str] = None,
    ) -> AsyncIterator[Dict[str, Any]]:
        """Yields host events forever by long-polling ``events_wait``. After a
        ``reset`` (the cursor was unknown) a ``{"kind": "reset"}`` marker is
        yielded first: refresh what you show. :attr:`cursor` keeps the last
        cursor, to resume after a reconnect. ``session`` watches that candi
        session (in scope) instead of the operator's own; ``pane`` may be
        qualified (``<session>/<pane>``)."""
        self.cursor = cursor
        while True:
            args: Dict[str, Any] = {"timeout": timeout}
            if self.cursor:
                args["cursor"] = self.cursor
            if kinds:
                args["kinds"] = list(kinds)
            if pane:
                args["pane"] = pane
            if session:
                args["session"] = session
            proj = project if project is not None else self._project
            if proj is not None:
                args["project"] = proj
            r = await self.call_json("events_wait", args)
            self.cursor = r.get("cursor", self.cursor)
            if r.get("reset"):
                yield {"kind": "reset"}
            for ev in r.get("events") or []:
                yield ev

    cursor: Optional[str] = None
