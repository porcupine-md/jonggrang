"""The device side: pairing and opening operator streams over lite."""

from __future__ import annotations

import asyncio
import json
import random
from typing import Any, Awaitable, Callable, Optional, Union

from .errors import (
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
    ) -> Machine:
        """Pairs with a host over lite: sends the one-time ``code`` (any case,
        dashes and spaces ignored) and this device's ``name``, waits for the
        host user to approve (up to ``timeout`` seconds) and saves the host.
        Raises :class:`PairRefused` with the host's reason."""
        a = addr if isinstance(addr, LiteAddr) else LiteAddr.parse(addr)
        hid = parse_host_id(host_id)
        s = await LiteStream.open(a, self.key.seed, hid, ALPN_PAIR, connect=self._connect)
        try:
            req = {"code": code, "name": name or self.name}
            await s.write(json.dumps(req).encode() + b"\n")
            line = await asyncio.wait_for(_read_line(s), timeout)
        except asyncio.TimeoutError:
            raise PairRefused("no answer from the host (timed out)") from None
        finally:
            await s.close()
        try:
            reply = json.loads(line)
        except ValueError:
            raise ProtocolError(f"bad pair reply: {line[:200]!r}") from None
        if not reply.get("ok"):
            raise PairRefused(str(reply.get("error") or "pairing refused"))
        m = Machine(
            name=machine_name or hid.hex()[:10],
            id=hid.hex(),
            ticket=str(a),
            mode=str(reply.get("mode", "")),
            expires=reply.get("expires"),
            transport="lite",
        )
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
        it). Keyword arguments go to :meth:`pair_lite`. An iroh URI raises
        :class:`InvalidError` (it needs an iroh client)."""
        u = parse_pair_uri(uri)
        last: Exception = InvalidError("pairing URI without an address")
        for a in [*u.addrs, *u.ws]:
            try:
                return await self.pair_lite(a, u.host, u.code, name, **kw)
            except Unreachable as e:
                last = e
        raise last

    async def operator(
        self,
        machine: Union[str, Machine],
        *,
        project: Optional[str] = None,
        max_record: int = 16384,
    ) -> Operator:
        """Opens and initialises an operator stream to a saved lite host
        (``machine``: a :class:`Machine`, or its name, id or address)."""
        m = machine if isinstance(machine, Machine) else self.store.machine(machine)
        if not m.is_lite:
            raise InvalidError(
                f"{m.name} is reached over {m.transport}; this SDK speaks lite only"
            )
        return await self.operator_lite(m.ticket, m.id, project=project, max_record=max_record)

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
