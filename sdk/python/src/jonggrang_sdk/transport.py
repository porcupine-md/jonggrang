"""Byte transports and the lite stream on top of them.

A :class:`Link` is a raw, ordered byte pipe to the host (TCP, or the binary
messages of a WebSocket). :class:`LiteStream` runs the lite Noise handshake
over a link and then carries one stream kind's bytes in encrypted records.

Other transports (iroh, a serial line …) plug in by implementing
:class:`Link` and passing a ``connect`` callable to
:meth:`LiteStream.open`, or by implementing :class:`ByteStream` directly
(the operator and pairing code only need ``write``, ``read`` and ``close``).
"""

from __future__ import annotations

import asyncio
import base64
import hashlib
import os
import struct
from typing import Awaitable, Callable, Optional, Tuple

from . import lite
from .errors import Closed, InvalidError, ProtocolError, Unreachable, classify_close
from .protocol import LITE_PORT, LITE_WS_PATH, STREAM_HEADER

CONNECT_TIMEOUT = 15.0
HANDSHAKE_TIMEOUT = 30.0


class LiteAddr:
    """``HOST[:PORT]`` (raw TCP) or ``ws://HOST[:PORT][/path]`` (WebSocket),
    the text form the Rust SDK stores as a lite machine's ``ticket``."""

    def __init__(self, host: str, port: int, ws_path: Optional[str] = None) -> None:
        self.host = host
        self.port = port
        self.ws_path = ws_path

    @classmethod
    def parse(cls, text: str) -> "LiteAddr":
        s = text.strip()
        bad = InvalidError(f"lite address {text!r}: want HOST[:PORT] or ws://HOST[:PORT]/path")
        ws_path = None
        if s.startswith("ws://"):
            rest = s[5:]
            i = rest.find("/")
            hp, ws_path = (rest[:i], rest[i:]) if i >= 0 else (rest, LITE_WS_PATH)
        else:
            hp = s[6:] if s.startswith("tcp://") else s
            if "/" in hp or "://" in hp:
                raise bad
        if not hp:
            raise bad
        if hp.startswith("["):
            end = hp.find("]")
            if end < 0:
                raise bad
            host, rest = hp[1:end], hp[end + 1 :]
            port_s = rest[1:] if rest.startswith(":") else ""
        elif hp.count(":") == 1:
            host, port_s = hp.split(":")
        else:
            host, port_s = hp, ""
        try:
            port = int(port_s) if port_s else LITE_PORT
        except ValueError:
            raise bad from None
        return cls(host, port, ws_path)

    @property
    def is_websocket(self) -> bool:
        return self.ws_path is not None

    @property
    def host_port(self) -> str:
        h = f"[{self.host}]" if ":" in self.host else self.host
        return f"{h}:{self.port}"

    def __str__(self) -> str:
        return f"ws://{self.host_port}{self.ws_path}" if self.ws_path else self.host_port

    def __repr__(self) -> str:
        return f"LiteAddr({str(self)!r})"

    def __eq__(self, other: object) -> bool:
        return isinstance(other, LiteAddr) and str(self) == str(other)


class Link:
    """A raw byte pipe to the host. Implement it for a new transport."""

    async def send(self, data: bytes) -> None:
        raise NotImplementedError

    async def recv(self) -> bytes:
        """Some bytes; ``b""`` at the end of the stream."""
        raise NotImplementedError

    async def close(self) -> None:
        raise NotImplementedError


class TcpLink(Link):
    """Raw TCP (the lite default)."""

    def __init__(self, r: asyncio.StreamReader, w: asyncio.StreamWriter) -> None:
        self._r, self._w = r, w

    @classmethod
    async def connect(cls, host: str, port: int, timeout: float = CONNECT_TIMEOUT) -> "TcpLink":
        try:
            r, w = await asyncio.wait_for(asyncio.open_connection(host, port), timeout)
        except (OSError, asyncio.TimeoutError) as e:
            raise Unreachable(f"connecting to {host}:{port}: {e or 'timed out'}") from e
        return cls(r, w)

    async def send(self, data: bytes) -> None:
        try:
            self._w.write(data)
            await self._w.drain()
        except OSError as e:
            raise Closed(f"connection lost: {e}") from e

    async def recv(self) -> bytes:
        try:
            return await self._r.read(65536)
        except OSError as e:
            raise Closed(f"connection lost: {e}") from e

    async def close(self) -> None:
        self._w.close()
        try:
            await self._w.wait_closed()
        except OSError:
            pass


class WebSocketLink(TcpLink):
    """A WebSocket (RFC 6455) client over TCP: binary messages carry the
    lite byte stream. Minimal and stdlib-only (no TLS: lite is for a LAN
    or VPN, and Noise encrypts the content)."""

    def __init__(self, r: asyncio.StreamReader, w: asyncio.StreamWriter) -> None:
        super().__init__(r, w)
        self._eof = False

    @classmethod
    async def connect(  # type: ignore[override]
        cls, host: str, port: int, path: str = LITE_WS_PATH, timeout: float = CONNECT_TIMEOUT
    ) -> "WebSocketLink":
        tcp = await TcpLink.connect(host, port, timeout)
        link = cls(tcp._r, tcp._w)
        key = base64.b64encode(os.urandom(16)).decode()
        hp = f"[{host}]" if ":" in host else host
        req = (
            f"GET {path} HTTP/1.1\r\nHost: {hp}:{port}\r\nUpgrade: websocket\r\n"
            f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
            "Sec-WebSocket-Version: 13\r\n\r\n"
        )
        try:
            link._w.write(req.encode())
            await link._w.drain()
            head = await asyncio.wait_for(link._r.readuntil(b"\r\n\r\n"), timeout)
        except (OSError, asyncio.TimeoutError, asyncio.IncompleteReadError) as e:
            await link.close()
            raise Unreachable(f"WebSocket upgrade at {hp}:{port}{path} failed: {e}") from e
        lines = head.decode("latin-1").split("\r\n")
        want = base64.b64encode(
            hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()
        ).decode()
        accept = ""
        for line in lines[1:]:
            k, _, v = line.partition(":")
            if k.strip().lower() == "sec-websocket-accept":
                accept = v.strip()
        if " 101 " not in lines[0] + " " or accept != want:
            await link.close()
            raise Unreachable(f"WebSocket upgrade at {hp}:{port}{path} refused: {lines[0]}")
        return link

    def _frame(self, opcode: int, payload: bytes) -> bytes:
        n = len(payload)
        head = bytes([0x80 | opcode])
        if n < 126:
            head += bytes([0x80 | n])
        elif n < 65536:
            head += bytes([0x80 | 126]) + struct.pack(">H", n)
        else:
            head += bytes([0x80 | 127]) + struct.pack(">Q", n)
        mask = os.urandom(4)
        return head + mask + _xor_mask(payload, mask)

    async def send(self, data: bytes) -> None:
        await super().send(self._frame(0x2, data))

    async def recv(self) -> bytes:
        if self._eof:
            return b""
        try:
            while True:
                b0, b1 = await self._r.readexactly(2)
                op, n = b0 & 0x0F, b1 & 0x7F
                if n == 126:
                    (n,) = struct.unpack(">H", await self._r.readexactly(2))
                elif n == 127:
                    (n,) = struct.unpack(">Q", await self._r.readexactly(8))
                mask = await self._r.readexactly(4) if b1 & 0x80 else None
                payload = await self._r.readexactly(n)
                if mask:
                    payload = _xor_mask(payload, mask)
                if op in (0x0, 0x2):  # continuation or binary: stream bytes
                    if payload:
                        return payload
                elif op == 0x8:
                    self._eof = True
                    try:
                        await super().send(self._frame(0x8, payload[:2]))
                    except Closed:
                        pass
                    return b""
                elif op == 0x9:
                    await super().send(self._frame(0xA, payload))
                elif op == 0x1:
                    raise ProtocolError("unexpected WebSocket text message")
        except asyncio.IncompleteReadError:
            self._eof = True
            return b""
        except OSError as e:
            raise Closed(f"connection lost: {e}") from e


def _xor_mask(data: bytes, mask: bytes) -> bytes:
    n = len(data)
    if n == 0:
        return b""
    m = (mask * (n // 4 + 1))[:n]
    return (int.from_bytes(data, "big") ^ int.from_bytes(m, "big")).to_bytes(n, "big")


async def connect_link(addr: LiteAddr, timeout: float = CONNECT_TIMEOUT) -> Link:
    """A :class:`TcpLink` or :class:`WebSocketLink` for ``addr``."""
    if addr.ws_path is not None:
        return await WebSocketLink.connect(addr.host, addr.port, addr.ws_path, timeout)
    return await TcpLink.connect(addr.host, addr.port, timeout)


class ByteStream:
    """An ordered, reliable, encrypted byte stream of one kind (what the
    pairing and operator layers need)."""

    async def write(self, data: bytes) -> None:
        raise NotImplementedError

    async def read(self) -> bytes:
        """Some stream bytes; ``b""`` when the host ended the stream cleanly."""
        raise NotImplementedError

    async def close(self) -> None:
        raise NotImplementedError


class LiteStream(ByteStream):
    """One lite connection: the Noise handshake, then records. The stream
    header ``JGT\\x01`` is written by :meth:`open`."""

    def __init__(self, link: Link, transport: lite.Transport) -> None:
        self._link = link
        self._t = transport
        self._buf = bytearray()
        self._wlock = asyncio.Lock()
        self.closed: Optional[Exception] = None

    @property
    def handshake_hash(self) -> bytes:
        return self._t.handshake_hash

    @classmethod
    async def open(
        cls,
        addr: LiteAddr,
        device_seed: bytes,
        host_id: bytes,
        alpn: bytes,
        max_record: int = 16384,
        connect: Optional[Callable[[LiteAddr], Awaitable[Link]]] = None,
        timeout: float = HANDSHAKE_TIMEOUT,
    ) -> "LiteStream":
        """Connects, runs the handshake for ``alpn`` and writes the header.
        A refusal raises the typed error of its close code."""
        link = await (connect or connect_link)(addr)
        try:
            init = lite.Initiator(device_seed, host_id, os.urandom(32))
            await link.send(lite.frame(init.hello(alpn, max_record)))
            buf = bytearray()
            msg, rest = await asyncio.wait_for(_read_message(link, buf), timeout)
            t = init.finish(msg)
            s = cls(link, t)
            s._buf = bytearray(rest)
            await s.write(STREAM_HEADER)
            return s
        except asyncio.TimeoutError as e:
            await link.close()
            raise Unreachable(f"lite handshake with {addr} timed out") from e
        except BaseException:
            await link.close()
            raise

    async def write(self, data: bytes) -> None:
        if self.closed is not None:
            raise self.closed
        async with self._wlock:
            await self._link.send(self._t.seal_data(bytes(data)))

    async def read(self) -> bytes:
        if self.closed is not None:
            raise self.closed
        while True:
            try:
                msg, rest = await _read_message(self._link, self._buf)
            except Closed as e:
                self.closed = e
                raise
            self._buf = bytearray(rest)
            rec = self._t.open(msg)
            if isinstance(rec, lite.Data):
                if rec.data:
                    return rec.data
                continue
            err = classify_close(rec.code, rec.reason)
            self.closed = err
            if rec.code == 0:
                return b""
            raise err

    async def close(self, code: int = 0, reason: str = "") -> None:
        if self.closed is None:
            self.closed = Closed("closed by this client")
            try:
                async with self._wlock:
                    await self._link.send(self._t.seal_close(code, reason))
            except Exception:
                pass
        await self._link.close()


async def _read_message(link: Link, buf: bytearray) -> Tuple[bytes, bytes]:
    while True:
        r = lite.take_message(buf)
        if r is not None:
            start, end = r
            return bytes(buf[start:end]), bytes(buf[end:])
        chunk = await link.recv()
        if not chunk:
            raise Closed("the host closed the connection")
        buf.extend(chunk)
