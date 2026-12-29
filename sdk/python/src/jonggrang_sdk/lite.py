"""The lite transport's handshake and records, sans-I/O.

``Noise_IK_25519_ChaChaPoly_SHA256`` with the prologue ``jonggrang-lite/1``,
exactly as ``crates/jonggrang-sdk-core/src/lite.rs`` (the host side). Both
static keys are the peers' ed25519 keys converted to X25519. The device
knows the host's key from its id, so the handshake is one round trip::

    <- s                          (host static, from the host id)
    -> e, es, s, ss   Hello       device id, max record, ALPN of the stream kind
    <- e, ee, se      Reply       close code (0: accepted), max record, reason

Every handshake and transport message travels as ``[len u16 BE][message]``.
After the handshake each message is one encrypted record whose plaintext is
``[type u8][body]``: type 0 data, type 1 close (``[code u32 BE][reason]``).
"""

from __future__ import annotations

import hashlib
import hmac
import struct
from dataclasses import dataclass
from typing import List, Optional, Tuple, Union

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.asymmetric.x25519 import (
    X25519PrivateKey,
    X25519PublicKey,
)
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

from .errors import ProtocolError, classify_close

PROTOCOL_NAME = b"Noise_IK_25519_ChaChaPoly_SHA256"
PROLOGUE = b"jonggrang-lite/1"
HELLO_VERSION = 1
TAG_LEN = 16
MAX_MESSAGE = 65535
MIN_RECORD = 1024
HELLO_OVERHEAD = 32 + 32 + TAG_LEN + TAG_LEN
REPLY_OVERHEAD = 32 + TAG_LEN
RECORD_DATA = 0
RECORD_CLOSE = 1

# --- keys ---

_P = 2**255 - 19
_D = (-121665 * pow(121666, _P - 2, _P)) % _P
_SQRT_M1 = pow(2, (_P - 1) // 4, _P)


def ed25519_public(seed: bytes) -> bytes:
    """The ed25519 public key (device or host id) of a 32-byte seed."""
    return (
        Ed25519PrivateKey.from_private_bytes(bytes(seed))
        .public_key()
        .public_bytes(Encoding.Raw, PublicFormat.Raw)
    )


def x25519_secret(seed: bytes) -> bytes:
    """The X25519 private key of an ed25519 seed: the clamped first half of
    SHA-512(seed), the scalar ed25519 itself signs with."""
    s = bytearray(hashlib.sha512(bytes(seed)).digest()[:32])
    s[0] &= 248
    s[31] &= 127
    s[31] |= 64
    return bytes(s)


def _decompress(pub: bytes) -> Optional[Tuple[int, int]]:
    y = int.from_bytes(pub, "little")
    sign = y >> 255
    y &= (1 << 255) - 1
    if y >= _P:
        return None
    u = (y * y - 1) % _P
    v = (_D * y * y + 1) % _P
    x2 = u * pow(v, _P - 2, _P) % _P
    x = pow(x2, (_P + 3) // 8, _P)
    if (x * x - x2) % _P != 0:
        x = x * _SQRT_M1 % _P
    if (x * x - x2) % _P != 0:
        return None
    if x == 0 and sign:
        return None
    if (x & 1) != sign:
        x = _P - x
    return x, y


def _add(a: Tuple[int, int], b: Tuple[int, int]) -> Tuple[int, int]:
    (x1, y1), (x2, y2) = a, b
    t = _D * x1 * x2 * y1 * y2 % _P
    x3 = (x1 * y2 + y1 * x2) * pow(1 + t, _P - 2, _P) % _P
    y3 = (y1 * y2 + x1 * x2) * pow(1 - t, _P - 2, _P) % _P
    return x3, y3


def x25519_public(ed_public: bytes) -> Optional[bytes]:
    """The X25519 public key of an ed25519 public key; ``None`` when it is
    not a valid point or a low-order one."""
    if len(ed_public) != 32:
        return None
    pt = _decompress(bytes(ed_public))
    if pt is None:
        return None
    q = pt
    for _ in range(3):  # 8 * P
        q = _add(q, q)
    if q == (0, 1):
        return None
    y = pt[1]
    u = (1 + y) * pow((1 - y) % _P, _P - 2, _P) % _P
    return u.to_bytes(32, "little")


def _x25519_base(secret: bytes) -> bytes:
    return (
        X25519PrivateKey.from_private_bytes(secret)
        .public_key()
        .public_bytes(Encoding.Raw, PublicFormat.Raw)
    )


def _dh(secret: bytes, public: bytes) -> bytes:
    try:
        out = X25519PrivateKey.from_private_bytes(secret).exchange(
            X25519PublicKey.from_public_bytes(public)
        )
    except ValueError as e:  # all-zero result: a low-order point
        raise ProtocolError("invalid or low-order public key") from e
    if out == bytes(32):
        raise ProtocolError("invalid or low-order public key")
    return out


# --- Noise symmetric state ---


def _hmac(key: bytes, *parts: bytes) -> bytes:
    m = hmac.new(key, digestmod=hashlib.sha256)
    for p in parts:
        m.update(p)
    return m.digest()


def _hkdf2(ck: bytes, ikm: bytes) -> Tuple[bytes, bytes]:
    temp = _hmac(ck, ikm)
    o1 = _hmac(temp, b"\x01")
    o2 = _hmac(temp, o1, b"\x02")
    return o1, o2


class _Cipher:
    def __init__(self, k: Optional[bytes]) -> None:
        self.k = k
        self.n = 0
        self._aead = ChaCha20Poly1305(k) if k is not None else None

    def _nonce(self) -> bytes:
        if self.n >= 2**64 - 1:
            raise ProtocolError("lite nonce exhausted; reconnect")
        return b"\x00\x00\x00\x00" + struct.pack("<Q", self.n)

    def encrypt(self, ad: bytes, pt: bytes) -> bytes:
        if self._aead is None:
            return pt
        ct = self._aead.encrypt(self._nonce(), pt, ad)
        self.n += 1
        return ct

    def decrypt(self, ad: bytes, ct: bytes) -> bytes:
        if self._aead is None:
            return ct
        if len(ct) < TAG_LEN:
            raise ProtocolError("lite message truncated")
        try:
            pt = self._aead.decrypt(self._nonce(), ct, ad)
        except Exception as e:  # InvalidTag
            raise ProtocolError("lite handshake or record failed to authenticate") from e
        self.n += 1
        return pt


class _Symmetric:
    def __init__(self) -> None:
        self.ck = PROTOCOL_NAME
        self.h = PROTOCOL_NAME
        self.cs = _Cipher(None)
        self.mix_hash(PROLOGUE)

    def mix_hash(self, data: bytes) -> None:
        self.h = hashlib.sha256(self.h + data).digest()

    def mix_key(self, ikm: bytes) -> None:
        self.ck, k = _hkdf2(self.ck, ikm)
        self.cs = _Cipher(k)

    def encrypt_and_hash(self, pt: bytes) -> bytes:
        ct = self.cs.encrypt(self.h, pt)
        self.mix_hash(ct)
        return ct

    def decrypt_and_hash(self, ct: bytes) -> bytes:
        pt = self.cs.decrypt(self.h, ct)
        self.mix_hash(ct)
        return pt

    def split(self) -> Tuple[_Cipher, _Cipher]:
        k1, k2 = _hkdf2(self.ck, b"")
        return _Cipher(k1), _Cipher(k2)


# --- payloads ---


def encode_hello(device_id: bytes, max_record: int, alpn: bytes) -> bytes:
    """``[version u8][device id 32][max record u16 BE][alpn len u8][alpn]``."""
    if not MIN_RECORD <= max_record <= MAX_MESSAGE:
        raise ValueError("max_record must be 1024..65535")
    if len(alpn) > 255:
        raise ValueError("alpn too long")
    return bytes([HELLO_VERSION]) + device_id + struct.pack(">HB", max_record, len(alpn)) + alpn


@dataclass
class Reply:
    """The host's answer: ``code`` 0 accepts, else a close code."""

    code: int
    max_record: int
    reason: str

    @staticmethod
    def decode(b: bytes) -> "Reply":
        if len(b) < 6:
            raise ProtocolError("malformed lite reply")
        code, max_record = struct.unpack(">IH", b[:6])
        try:
            reason = b[6:].decode("utf-8")
        except UnicodeDecodeError as e:
            raise ProtocolError("malformed lite reply") from e
        if code == 0 and max_record < MIN_RECORD:
            raise ProtocolError("malformed lite reply")
        return Reply(code, max_record, reason)


@dataclass
class Data:
    """A data record: stream bytes."""

    data: bytes


@dataclass
class Close:
    """A close record: the sender closes the connection (last record)."""

    code: int
    reason: str


Record = Union[Data, Close]


# --- handshake ---


class Initiator:
    """The device's side of the handshake.

    ``ephemeral`` is 32 fresh random bytes (``os.urandom``); never reuse them.
    """

    def __init__(self, device_seed: bytes, host_id: bytes, ephemeral: bytes) -> None:
        rs = x25519_public(host_id)
        if rs is None:
            raise ProtocolError("invalid or low-order host key")
        self._sym = _Symmetric()
        self._sym.mix_hash(rs)
        self._s = x25519_secret(device_seed)
        self._rs = rs
        self._e = bytes(ephemeral)
        self.device_id = ed25519_public(device_seed)
        self._max_record = MIN_RECORD

    def hello(self, alpn: bytes, max_record: int) -> bytes:
        """The first message (``-> e, es, s, ss``) asking for ``alpn``."""
        payload = encode_hello(self.device_id, max_record, alpn)
        self._max_record = max_record
        e_pub = _x25519_base(self._e)
        self._sym.mix_hash(e_pub)
        self._sym.mix_key(_dh(self._e, self._rs))
        out = e_pub + self._sym.encrypt_and_hash(_x25519_base(self._s))
        self._sym.mix_key(_dh(self._s, self._rs))
        return out + self._sym.encrypt_and_hash(payload)

    def finish(self, msg: bytes) -> "Transport":
        """Reads the host's reply (``<- e, ee, se``). Raises
        the typed error of the close code (:func:`classify_close`) when refused."""
        if len(msg) < REPLY_OVERHEAD:
            raise ProtocolError("lite message truncated")
        re = msg[:32]
        self._sym.mix_hash(re)
        self._sym.mix_key(_dh(self._e, re))
        self._sym.mix_key(_dh(self._s, re))
        reply = Reply.decode(self._sym.decrypt_and_hash(msg[32:]))
        if reply.code != 0:
            raise classify_close(reply.code, reply.reason)
        send, recv = self._sym.split()
        return Transport(send, recv, reply.max_record, self._max_record, self._sym.h)


class Transport:
    """The encrypted channel after the handshake (Noise transport phase)."""

    def __init__(self, send: _Cipher, recv: _Cipher, send_max: int, recv_max: int, h: bytes):
        self._send = send
        self._recv = recv
        self.send_max = send_max
        self.recv_max = recv_max
        self.handshake_hash = h

    @property
    def max_data(self) -> int:
        """The most stream bytes one record carries to the peer."""
        return self.send_max - TAG_LEN - 1

    def _seal(self, pt: bytes) -> bytes:
        n = len(pt) + TAG_LEN
        if n > self.send_max:
            raise ProtocolError(f"lite message of {n} bytes is too large")
        return struct.pack(">H", n) + self._send.encrypt(b"", pt)

    def seal_data(self, data: bytes) -> bytes:
        """``data`` as length-prefixed records, split at :attr:`max_data`."""
        step = self.max_data
        return b"".join(
            self._seal(bytes([RECORD_DATA]) + data[i : i + step])
            for i in range(0, len(data), step)
        )

    def seal_close(self, code: int, reason: str) -> bytes:
        """A length-prefixed close record (the reason is cut to fit)."""
        r = reason.encode("utf-8")[: self.max_data - 4].decode("utf-8", "ignore")
        return self._seal(bytes([RECORD_CLOSE]) + struct.pack(">I", code) + r.encode())

    def open(self, msg: bytes) -> Record:
        """Decrypts one transport message (without its length prefix)."""
        if len(msg) > self.recv_max:
            raise ProtocolError(f"lite message of {len(msg)} bytes is too large")
        pt = self._recv.decrypt(b"", msg)
        if pt[:1] == bytes([RECORD_DATA]):
            return Data(pt[1:])
        if pt[:1] == bytes([RECORD_CLOSE]) and len(pt) >= 5:
            (code,) = struct.unpack(">I", pt[1:5])
            try:
                return Close(code, pt[5:].decode("utf-8"))
            except UnicodeDecodeError as e:
                raise ProtocolError("malformed lite close record") from e
        raise ProtocolError("malformed lite record")


def frame(msg: bytes) -> bytes:
    """``[len u16 BE][msg]`` (for the handshake messages)."""
    if len(msg) > MAX_MESSAGE:
        raise ProtocolError(f"lite message of {len(msg)} bytes is too large")
    return struct.pack(">H", len(msg)) + msg


def take_message(buf: Union[bytes, bytearray]) -> Optional[Tuple[int, int]]:
    """The range ``(start, end)`` of one complete length-prefixed message at
    the front of ``buf``, or ``None`` while more bytes are needed."""
    if len(buf) < 2:
        return None
    (n,) = struct.unpack(">H", bytes(buf[:2]))
    return (2, 2 + n) if len(buf) >= 2 + n else None


__all__: List[str] = [
    "PROTOCOL_NAME",
    "PROLOGUE",
    "MIN_RECORD",
    "MAX_MESSAGE",
    "Initiator",
    "Transport",
    "Reply",
    "Data",
    "Close",
    "Record",
    "ed25519_public",
    "x25519_secret",
    "x25519_public",
    "encode_hello",
    "frame",
    "take_message",
]
