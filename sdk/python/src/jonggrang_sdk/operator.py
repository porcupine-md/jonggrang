"""The operator stream: JSON-RPC 2.0 lines (MCP over stdio framing) over a
:class:`~jonggrang_sdk.transport.ByteStream`, with calls multiplexed by id."""

from __future__ import annotations

import asyncio
import base64
import binascii
import copy
import itertools
import json
from dataclasses import dataclass, field
from typing import Any, AsyncIterator, Callable, Dict, List, Optional, Sequence, Union

from ._tools import AsyncTools
from .errors import Closed, InvalidError, JonggrangError, ProtocolError, Refused, RpcError, tool_error
from .protocol import MAX_LINE_BYTES, MCP_PROTOCOL_VERSIONS
from .transport import ByteStream

__version__ = "0.53.0"

#: The notification an operator server sends when a call starts waiting for
#: the host user's confirm (control mode).
CONFIRM_PENDING = "notifications/jonggrang/confirm_pending"

#: The ``initialize`` capability that opts in to server push of events.
EVENTS_CAPABILITY = "jonggrang/events"
#: The capability a host advertises when it serves ``pane/subscribe``.
PANE_CAPABILITY = "jonggrang/pane"
#: The notification that carries pushed events.
EVENTS_NOTIFICATION = "notifications/jonggrang/events"
#: The notification that carries a pane stream's output.
PANE_OUTPUT = "pane/output"

_subscription_seq = itertools.count(1)


@dataclass
class PaneEvent:
    """What a pane stream delivers (the Rust SDK's ``PaneEvent``).

    ``kind`` is ``snapshot`` (first: ``snapshot`` has ``cols``, ``rows``,
    ``alternate_screen``, ``cursor``, ``scrollback``, ``screen``, ``title``;
    render at its size), ``data`` (``data``: raw VT output from where the
    snapshot ends), ``resize`` (``cols``, ``rows``), and last ``exit`` (the
    pane is gone) or ``lagged`` (this viewer fell behind: open a new
    stream). A host error mid-stream raises :class:`Refused`."""

    kind: str
    snapshot: Optional[Dict[str, Any]] = None
    data: bytes = b""
    cols: int = 0
    rows: int = 0


def decode_pane_output(p: Dict[str, Any]) -> Union[PaneEvent, JonggrangError, None]:
    """One ``pane/output`` notification's params as an event, an error
    (``error`` kind, or a malformed frame), or ``None`` for a kind this SDK
    does not know (protocol 1 is additive)."""
    kind = p.get("kind")
    if kind == "snapshot":
        snap = p.get("snapshot")
        if not isinstance(snap, dict) or not isinstance(snap.get("cols"), int) or not isinstance(snap.get("rows"), int):
            return ProtocolError("pane snapshot: malformed")
        return PaneEvent("snapshot", snapshot=snap, cols=snap["cols"], rows=snap["rows"])
    if kind == "data":
        b = p.get("b64")
        if not isinstance(b, str):
            return ProtocolError("pane data: no b64")
        try:
            return PaneEvent("data", data=base64.b64decode(b, validate=True))
        except (binascii.Error, ValueError):
            return ProtocolError("pane data: bad base64")
    if kind == "resize":
        c, r = p.get("cols"), p.get("rows")
        if not isinstance(c, int) or not isinstance(r, int):
            return ProtocolError("bad resize")
        return PaneEvent("resize", cols=c, rows=r)
    if kind in ("exit", "lagged"):
        return PaneEvent(str(kind))
    if kind == "error":
        m = p.get("message")
        return Refused(m if isinstance(m, str) else "pane stream error")
    return None


class PaneStream:
    """A pane watched over the operator connection (``pane/subscribe``):
    ``async for ev in stream`` or :meth:`next`. :meth:`close` (or leaving
    ``async with``) stops watching with ``pane/unsubscribe``; the pane keeps
    running."""

    def __init__(self, op: "Operator") -> None:
        self._op = op
        self.stream = ""
        self.pane = ""
        self._q: "asyncio.Queue[Union[PaneEvent, JonggrangError, None]]" = asyncio.Queue()
        self._early: List[Dict[str, Any]] = []
        self._started = False
        self._ended = False
        self._closed = False

    def _on_output(self, p: Dict[str, Any]) -> None:
        if not self._started:
            if len(self._early) < 1024:
                self._early.append(p)
        elif p.get("stream") == self.stream:
            self._feed(p)

    def _on_end(self, err: JonggrangError) -> None:
        if not self._ended:
            self._ended = True
            self._q.put_nowait(err)

    def _feed(self, p: Dict[str, Any]) -> None:
        if self._ended:
            return
        ev = decode_pane_output(p)
        if ev is None:
            return
        self._q.put_nowait(ev)
        if isinstance(ev, JonggrangError) or ev.kind in ("exit", "lagged"):
            self._ended = True
            self._q.put_nowait(None)
            self._op._off_pane(self)

    def _start(self, stream: str, pane: str) -> None:
        self.stream, self.pane, self._started = stream, pane, True
        early, self._early = self._early, []
        for p in early:
            if p.get("stream") == stream:
                self._feed(p)

    async def next(self) -> Optional[PaneEvent]:
        """The next event; ``None`` after the last one. Raises a host error
        (:class:`Refused`) or a closed connection (:class:`Closed`)."""
        if self._closed and self._q.empty():
            return None
        item = await self._q.get()
        if item is None:
            self._q.put_nowait(None)  # stays ended
            return None
        if isinstance(item, JonggrangError):
            self._q.put_nowait(None)
            raise item
        return item

    def __aiter__(self) -> "PaneStream":
        return self

    async def __anext__(self) -> PaneEvent:
        ev = await self.next()
        if ev is None:
            raise StopAsyncIteration
        return ev

    async def close(self) -> None:
        """Stops watching (idempotent)."""
        if self._closed:
            return
        self._closed = True
        live = not self._ended
        self._ended = True
        self._op._off_pane(self)
        self._q.put_nowait(None)
        if live and self._op._closed is None:
            try:
                await self._op.request("pane/unsubscribe", {"stream": self.stream}, timeout=5.0)
            except JonggrangError:
                pass

    async def __aenter__(self) -> "PaneStream":
        return self

    async def __aexit__(self, *exc: Any) -> None:
        await self.close()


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
        #: ``capabilities`` of the ``initialize`` result.
        self.capabilities: Dict[str, Any] = {}
        # Shared by with_project views (copy.copy keeps the same objects).
        self._subs: Dict[str, "asyncio.Queue[Any]"] = {}
        self._panes: List[PaneStream] = []

    # --- lifecycle ---

    @classmethod
    async def start(
        cls, stream: ByteStream, client_name: str = "jonggrang-sdk-python", push: bool = False
    ) -> "Operator":
        """Starts the reader, sends ``initialize`` and
        ``notifications/initialized``. ``push`` opts in to server push of
        events: :meth:`events` then subscribes instead of long-polling, when
        the host grants it."""
        op = cls(stream)
        op._reader = asyncio.ensure_future(op._read_loop())
        try:
            r = await op.request(
                "initialize",
                {
                    "protocolVersion": MCP_PROTOCOL_VERSIONS[0],
                    "capabilities": {"experimental": {EVENTS_CAPABILITY: {}}} if push else {},
                    "clientInfo": {"name": client_name, "version": __version__},
                },
            )
            caps = r.get("capabilities")
            op.capabilities = caps if isinstance(caps, dict) else {}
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

    def _experimental(self, key: str) -> Dict[str, Any]:
        exp = self.capabilities.get("experimental")
        v = exp.get(key) if isinstance(exp, dict) else None
        return v if isinstance(v, dict) else {}

    @property
    def push_events(self) -> bool:
        """Whether the host pushes events (asked for with ``push`` and granted)."""
        return self._experimental(EVENTS_CAPABILITY).get("push") is True

    @property
    def pane_streams(self) -> bool:
        """Whether the host serves pane streams on this connection (``pane/subscribe``)."""
        return self._experimental(PANE_CAPABILITY).get("stream") is True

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
        for q in self._subs.values():
            q.put_nowait(self._closed)
        for ps in list(self._panes):
            ps._on_end(self._closed)
        self._panes.clear()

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
            method = msg.get("method")
            if method == CONFIRM_PENDING and isinstance(p, dict) and "id" in p:
                for cb in list(self._confirm_listeners):
                    try:
                        cb(p)
                    except Exception:  # noqa: BLE001 - a listener's error is its own
                        pass
            elif method == EVENTS_NOTIFICATION and isinstance(p, dict):
                q = self._subs.get(p.get("subscription"))  # type: ignore[arg-type]
                if q is not None:
                    q.put_nowait(p)
            elif method == PANE_OUTPUT and isinstance(p, dict):
                for ps in list(self._panes):
                    ps._on_output(p)
            return  # another notification
        f = self._pending.pop(msg["id"], None) if isinstance(msg["id"], int) else None
        if f is None or f.done():
            return
        if "error" in msg:
            e = msg["error"] or {}
            d = e.get("data")
            hc = d.get("code") if isinstance(d, dict) else None
            f.set_exception(
                RpcError(
                    int(e.get("code", 0)),
                    str(e.get("message", "")),
                    hc if isinstance(hc, str) else None,
                )
            )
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
        sent = False
        try:
            await self._send(msg)
            sent = True
            if timeout is None:
                return await fut
            return await asyncio.wait_for(fut, timeout)
        except asyncio.TimeoutError:
            self._cancel_remote(rid, "timeout")
            raise Closed(f"{method} timed out after {timeout}s") from None
        except asyncio.CancelledError:
            if sent:
                self._cancel_remote(rid, "cancelled")
            raise
        finally:
            self._pending.pop(rid, None)

    def _cancel_remote(self, rid: int, reason: str) -> None:
        """Sends ``notifications/cancelled`` for request ``rid`` in the
        background: a pending ``events_wait`` ends, the reply is dropped."""
        if self._closed is not None:
            return

        async def send() -> None:
            try:
                await self.send_notification("notifications/cancelled", {"requestId": rid, "reason": reason})
            except Exception:  # noqa: BLE001 - best effort
                pass

        try:
            asyncio.get_running_loop().create_task(send())
        except RuntimeError:
            pass

    async def send_notification(self, method: str, params: Any = None) -> None:
        msg: Dict[str, Any] = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        await self._send(msg)

    async def keepalive(self, timeout: Optional[float] = 30.0) -> None:
        """A keepalive round trip (the JSON-RPC ``ping`` method; works with
        every host). ``ping()`` is the ping tool: the server's clock and
        version, to measure latency."""
        await self.request("ping", timeout=timeout)

    async def tools_list(self) -> List[Dict[str, Any]]:
        """The tools this stream's mode lists (``tools/list``)."""
        r = await self.request("tools/list", {})
        return list(r.get("tools", []))

    # --- tools ---

    async def call_raw(self, name: str, arguments: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        """``tools/call`` without interpretation: the raw result (``content``,
        ``isError``, on a refusal ``data.code`` (the stable machine code),
        and the host's ``jonggrang`` extras: ``code`` on a refusal (the
        older, finer code), ``confirm`` after a control-mode confirm)."""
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
            def code_in(k: str) -> Optional[str]:
                v = r.get(k)
                c = v.get("code") if isinstance(v, dict) else None
                return c if isinstance(c, str) else None

            raise tool_error(name, text, code_in("jonggrang"), code_in("data"))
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
        qualified (``<session>/<pane>``).

        When the host pushes events (:attr:`push_events`, asked for with
        ``push``) this subscribes (``events/subscribe``) instead and
        unsubscribes when the iteration ends (``aclose()`` or ``break``)."""
        if self.push_events:
            async for ev in self._pushed(cursor, kinds, project, pane, session):
                yield ev
            return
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

    async def _pushed(
        self,
        cursor: Optional[str],
        kinds: Optional[Sequence[str]],
        project: Optional[str],
        pane: Optional[str],
        session: Optional[str],
    ) -> AsyncIterator[Dict[str, Any]]:
        sub = f"sdk{next(_subscription_seq)}"
        q: "asyncio.Queue[Any]" = asyncio.Queue()
        self._subs[sub] = q
        subscribed = False
        self.cursor = cursor
        try:
            args: Dict[str, Any] = {"subscription": sub}
            if cursor:
                args["cursor"] = cursor
            if kinds:
                args["kinds"] = list(kinds)
            if pane:
                args["pane"] = pane
            if session:
                args["session"] = session
            proj = project if project is not None else self._project
            if proj is not None:
                args["project"] = proj
            r = await self.request("events/subscribe", args)
            subscribed = True
            if isinstance(r, dict):
                self.cursor = r.get("cursor", self.cursor)
                if r.get("reset"):
                    yield {"kind": "reset"}
            while True:
                n = await q.get()
                if isinstance(n, JonggrangError):
                    raise n
                self.cursor = n.get("cursor", self.cursor)
                if n.get("reset"):
                    yield {"kind": "reset"}
                for ev in n.get("events") or []:
                    yield ev
        finally:
            self._subs.pop(sub, None)
            if subscribed and self._closed is None:
                try:
                    await self.request("events/unsubscribe", {"subscription": sub}, timeout=5.0)
                except (JonggrangError, asyncio.CancelledError):
                    pass

    cursor: Optional[str] = None

    # --- pane streams ---

    async def pane_stream(self, pane: str, scrollback_lines: Optional[int] = None) -> PaneStream:
        """Watches one pane on this connection (``pane/subscribe``): a
        snapshot, then its raw output, resizes and the end, as
        :class:`PaneEvent`. For stdio connections, which have no separate
        pane stream; the host must offer it (:attr:`pane_streams`). ``pane``
        is a ``pane_list`` id, bare or ``<session>/<pane>``. Viewing only:
        type with ``pane_send`` / ``pane_keys``."""
        if not self.pane_streams:
            raise InvalidError("this host does not serve pane streams on the operator connection (pane/subscribe)")
        ps = PaneStream(self)
        self._panes.append(ps)
        try:
            args: Dict[str, Any] = {"pane": pane}
            if scrollback_lines is not None:
                args["scrollback_lines"] = scrollback_lines
            r = await self.request("pane/subscribe", args)
            if not isinstance(r, dict) or not isinstance(r.get("stream"), str):
                raise ProtocolError("pane/subscribe: no stream id in the reply")
        except BaseException:
            self._off_pane(ps)
            raise
        ps._start(r["stream"], r["pane"] if isinstance(r.get("pane"), str) else pane)
        return ps

    def _off_pane(self, ps: PaneStream) -> None:
        if ps in self._panes:
            self._panes.remove(ps)
