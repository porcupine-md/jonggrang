"""The device side: pairing and opening operator streams over lite."""

from __future__ import annotations

import asyncio
import json
import random
from typing import Any, Awaitable, Callable, Optional, Union

from .errors import (
    Cancelled,
    InvalidError,
    JonggrangError,
    PairRefused,
    ProtocolError,
    Unreachable,
)
from .operator import Operator
from .pairuri import parse_pair_uri
from .protocol import ALPN_OPERATOR, ALPN_PAIR
from .store import DeviceKey, FileStore, Machine, MemoryStore
from .transport import LiteAddr, LiteStream, Link

PAIR_TIMEOUT = 600.0

#: Pairing progress states passed to ``on_progress(state, detail)``:
#: ``connecting`` (detail: the address), ``waiting_for_approval`` (the
#: request is sent; the host user decides), then ``approved`` (detail: the
#: mode), ``denied`` (detail: the host's reason: wrong or used code, the user
#: said no) or ``expired`` (detail: why: no answer in time, or the code
#: expired). A cancelled pairing reports nothing more.
PAIR_STATES = ("connecting", "waiting_for_approval", "approved", "denied", "expired")

ProgressCallback = Callable[[str, Optional[str]], None]


def _report(cb: Optional[ProgressCallback], state: str, detail: Optional[str] = None) -> None:
    if cb is None:
        return
    try:
        cb(state, detail)
    except Exception:  # noqa: BLE001 - a callback's error is its own
        pass


def _is_expiry(reason: str) -> bool:
    r = reason.lower()
    return "timed out" in r or "expired" in r


def parse_host_id(host_id: Union[str, bytes]) -> bytes:
    """A host id (lowercase hex of its ed25519 key, as ``tunnel pair --lite``
    prints it) as 32 bytes."""
    if isinstance(host_id, bytes):
        b = host_id
    else:
        try:
            b = bytes.fromhex(host_id.strip())
        except ValueError:
            raise InvalidError(f"host id {host_id!r} is not hex") from None
    if len(b) != 32:
        raise InvalidError(f"host id {host_id!r} is not 32 bytes")
    return b


class Client:
    """A device: its key and the hosts it paired with (``store``: a
    :class:`FileStore`, :class:`MemoryStore` or your own with the same
    methods).

    ``connect`` replaces how a lite address is dialed (another
    :class:`~jonggrang_sdk.transport.Link`)."""

    def __init__(
        self,
        store: Optional[MemoryStore] = None,
        *,
        name: str = "jonggrang-sdk-python",
        connect: Optional[Callable[[LiteAddr], Awaitable[Link]]] = None,
    ) -> None:
        self.store = store if store is not None else MemoryStore()
        self.key: DeviceKey = self.store.load_or_create_key()
        self.name = name
        self._connect = connect

    @classmethod
    def from_dir(cls, directory: str, **kw: object) -> "Client":
        """A client whose key and hosts live in ``directory``."""
        return cls(FileStore(directory), **kw)  # type: ignore[arg-type]

    @property
    def device_id(self) -> str:
        return self.key.device_id

    async def pair_lite(
        self,
        addr: Union[str, LiteAddr],
        host_id: Union[str, bytes],
        code: str,
        name: Optional[str] = None,
        *,
        machine_name: Optional[str] = None,
        timeout: float = PAIR_TIMEOUT,
        on_progress: Optional[ProgressCallback] = None,
        cancel: Optional[asyncio.Event] = None,
        save: bool = True,
    ) -> Machine:
        """Pairs with a host over lite: sends the one-time ``code`` (any case,
        dashes and spaces ignored) and this device's ``name``, waits for the
        host user to approve (up to ``timeout`` seconds) and saves the host.
        Raises :class:`PairRefused` with the host's reason.

        ``on_progress(state, detail)`` is called as the pairing moves on (see
        :data:`PAIR_STATES`). Setting ``cancel`` closes the stream and raises
        :class:`Cancelled`."""
        a = addr if isinstance(addr, LiteAddr) else LiteAddr.parse(addr)
        hid = parse_host_id(host_id)
        if cancel is not None and cancel.is_set():
            raise Cancelled("pairing cancelled")
        _report(on_progress, "connecting", str(a))
        s = await LiteStream.open(a, self.key.seed, hid, ALPN_PAIR, connect=self._connect)

        def refused(reason: str) -> PairRefused:
            _report(on_progress, "expired" if _is_expiry(reason) else "denied", reason)
            return PairRefused(reason)

        try:
            if cancel is not None and cancel.is_set():
                raise Cancelled("pairing cancelled")
            req = {"code": code, "name": name or self.name}
            await s.write(json.dumps(req).encode() + b"\n")
            _report(on_progress, "waiting_for_approval")
            read = asyncio.ensure_future(_read_line(s))
            waits = {read}
            stop = asyncio.ensure_future(cancel.wait()) if cancel is not None else None
            if stop is not None:
                waits.add(stop)
            try:
                done, _ = await asyncio.wait(
                    waits, timeout=timeout, return_when=asyncio.FIRST_COMPLETED
                )
            finally:
                for f in waits:
                    if not f.done():
                        f.cancel()
            if read in done:
                line = read.result()
            elif stop is not None and stop in done:
                raise Cancelled("pairing cancelled")
            else:
                raise refused("no answer from the host (timed out)")
        finally:
            await s.close()
        try:
            reply = json.loads(line)
        except ValueError:
            raise ProtocolError(f"bad pair reply: {line[:200]!r}") from None
        if not reply.get("ok"):
            raise refused(str(reply.get("error") or "pairing refused"))
        _report(on_progress, "approved", str(reply.get("mode", "")))
        m = Machine(
            name=machine_name or hid.hex()[:10],
            id=hid.hex(),
            ticket=str(a),
            mode=str(reply.get("mode", "")),
            expires=reply.get("expires"),
            transport="lite",
        )
        if save:
            self.store.save_machine(m)
        return m

    async def pair_from_uri(
        self,
        uri: str,
        name: Optional[str] = None,
        **kw: Any,
    ) -> Machine:
        """Pairs with the host a pairing URI names: the ``jonggrang://pair?…``
        text of the QR code ``jonggrang tunnel pair --lite`` shows. Tries its
        TCP addresses, then its WebSocket URLs, in order, moving on only while
        one is :class:`Unreachable` (the code is one-time, so a refusal ends
        it). Keyword arguments go to :meth:`pair_lite` (``on_progress``,
        ``cancel`` ...). An iroh URI that carries lite addresses pairs over
        those and saves an ``iroh`` machine (its ticket, plus the addresses in
        ``lite``); one without raises :class:`InvalidError` (it needs an iroh
        client)."""
        u = parse_pair_uri(uri)
        last: Exception = InvalidError("pairing URI without an address")
        addrs = [*u.addrs, *u.ws]
        save = kw.pop("save", True)
        for a in addrs:
            try:
                m = await self.pair_lite(a, u.host, u.code, name, save=False, **kw)
            except Unreachable as e:
                last = e
                continue
            if u.transport == "iroh" and u.ticket:
                m.transport, m.ticket, m.lite = "iroh", u.ticket, addrs
            if save:
                self.store.save_machine(m)
            return m
        raise last

    async def operator(
        self,
        machine: Union[str, Machine],
        *,
        project: Optional[str] = None,
        max_record: int = 16384,
    ) -> Operator:
        """Opens and initialises an operator stream to a saved lite host
        (``machine``: a :class:`Machine`, or its name, id or address). An
        iroh host with lite addresses (``Machine.lite``) is reached over
        those, in order, moving on only while one is unreachable."""
        m = machine if isinstance(machine, Machine) else self.store.machine(machine)
        addrs = m.lite_addrs
        if not addrs:
            raise InvalidError(
                f"{m.name} is reached over {m.transport}; this SDK speaks lite only"
            )
        last: Exception = InvalidError("no lite address")
        for a in addrs:
            try:
                return await self.operator_lite(a, m.id, project=project, max_record=max_record)
            except Unreachable as e:
                last = e
        raise last

    async def operator_lite(
        self,
        addr: Union[str, LiteAddr],
        host_id: Union[str, bytes],
        *,
        project: Optional[str] = None,
        max_record: int = 16384,
    ) -> Operator:
        """Opens an operator stream to a lite address without the store."""
        a = addr if isinstance(addr, LiteAddr) else LiteAddr.parse(addr)
        s = await LiteStream.open(
            a,
            self.key.seed,
            parse_host_id(host_id),
            ALPN_OPERATOR,
            max_record=max_record,
            connect=self._connect,
        )
        op = await Operator.start(s, self.name)
        return op.with_project(project) if project is not None else op


async def _read_line(s: LiteStream) -> bytes:
    buf = bytearray()
    while b"\n" not in buf:
        chunk = await s.read()
        if not chunk:
            raise ProtocolError("the host closed the pair stream without a reply")
        buf.extend(chunk)
    return bytes(buf[: buf.index(b"\n")])


async def with_backoff(
    fn: Callable[[], Awaitable[object]],
    *,
    first: float = 1.0,
    cap: float = 60.0,
    attempts: Optional[int] = None,
) -> object:
    """Runs ``fn`` until it succeeds, retrying :attr:`retryable` errors (and
    :class:`HostStopped`) with exponential backoff and jitter."""
    from .errors import HostStopped

    delay, n = first, 0
    while True:
        try:
            return await fn()
        except (JonggrangError, Unreachable) as e:
            n += 1
            if not (e.retryable or isinstance(e, HostStopped)) or (
                attempts is not None and n >= attempts
            ):
                raise
            await asyncio.sleep(delay * (0.5 + random.random() / 2))
            delay = min(cap, delay * 2)
