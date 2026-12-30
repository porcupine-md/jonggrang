"""The pairing URI (docs/protocol.md, "Pairing URI"): the text of the QR code
``jonggrang tunnel pair --lite`` shows. This SDK speaks lite only: an iroh URI
(one with a ticket) raises :class:`InvalidError` saying it needs an iroh
client."""

from __future__ import annotations

import re
from dataclasses import dataclass, field
from typing import Dict, List, Optional
from urllib.parse import unquote_to_bytes

from .errors import InvalidError

PAIR_URI_PREFIX = "jonggrang://pair"
PAIR_URI_VERSION = 1
MODES = ("read-only", "control", "full")
_KEYS = {"v", "ticket", "code", "mode", "name", "expires", "lite", "host"}
_HEX64 = re.compile(r"[0-9a-fA-F]{64}")
_PCT = re.compile(r"%(?![0-9a-fA-F]{2})")


@dataclass
class PairUri:
    """A parsed lite pairing URI."""

    host: str
    """The host id: 64 lower-case hex digits."""
    code: str
    """The one-time code."""
    addrs: List[str] = field(default_factory=list)
    """TCP addresses (``HOST:PORT``), in the host's order."""
    ws: List[str] = field(default_factory=list)
    """WebSocket URLs (``ws://HOST:PORT/jonggrang-lite/1``)."""
    mode: Optional[str] = None
    """The mode the host offers (informational: the host decides)."""
    name: Optional[str] = None
    """The host's label."""
    expires: Optional[int] = None
    """When the one-time code expires, Unix seconds."""
    transport: str = "lite"


def _decode(v: str, key: str) -> str:
    if _PCT.search(v):
        raise InvalidError(f"pairing URI with a bad {key}")
    try:
        return unquote_to_bytes(v.replace("+", " ")).decode("utf-8")
    except UnicodeDecodeError:
        raise InvalidError(f"pairing URI with a bad {key}") from None


def parse_pair_uri(text: str) -> PairUri:
    """Parses a ``jonggrang://pair?…`` URI. Whitespace, a fragment and unknown
    parameters are ignored; of a parameter given twice the first counts
    (``addr`` and ``ws`` repeat). Raises :class:`InvalidError`, also for an
    iroh URI, which needs an iroh client."""
    s = text.strip().split("#", 1)[0]
    n = len(PAIR_URI_PREFIX)
    scheme = InvalidError(f"not a jonggrang pairing URI (want {PAIR_URI_PREFIX}?…)")
    if s[:n].lower() != PAIR_URI_PREFIX:
        raise scheme
    rest = s[n:]
    if rest.startswith("/"):
        rest = rest[1:]
    if rest and not rest.startswith("?"):
        raise scheme
    one: Dict[str, str] = {}
    addrs: List[str] = []
    ws: List[str] = []
    for part in rest[1:].split("&"):
        if not part:
            continue
        k, _, raw = part.partition("=")
        if k in ("addr", "ws"):
            v = _decode(raw, k)
            if v:
                (addrs if k == "addr" else ws).append(v)
        elif k in _KEYS:
            v = _decode(raw, k)
            one.setdefault(k, v)

    def get(k: str) -> Optional[str]:
        return one.get(k) or None

    v = get("v")
    if v is None or not v.isdigit() or int(v) == 0:
        raise InvalidError("pairing URI without a version (v=1)")
    if int(v) > PAIR_URI_VERSION:
        raise InvalidError(
            f"pairing URI version {v} is newer than this client understands "
            f"({PAIR_URI_VERSION}): update it"
        )
    code = get("code")
    if code is None:
        raise InvalidError("pairing URI without code")
    mode = get("mode")
    if mode is not None and mode not in MODES:
        raise InvalidError("pairing URI with a bad mode")
    exp = get("expires")
    if exp is not None and not exp.isdigit():
        raise InvalidError("pairing URI with a bad expires")
    if get("lite") != "1":
        if get("ticket") is None:
            raise InvalidError("pairing URI without ticket")
        raise InvalidError(
            "this pairing URI names an iroh host: it needs an iroh client (this SDK "
            "speaks lite; run `jonggrang tunnel pair --lite` on the host)"
        )
    host = get("host")
    if host is None:
        raise InvalidError("pairing URI without host")
    if not _HEX64.fullmatch(host):
        raise InvalidError("pairing URI with a bad host")
    if not addrs and not ws:
        raise InvalidError("pairing URI without addr")
    return PairUri(
        host=host.lower(),
        code=code,
        addrs=addrs,
        ws=ws,
        mode=mode,
        name=get("name"),
        expires=int(exp) if exp is not None else None,
    )
