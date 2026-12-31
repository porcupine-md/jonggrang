"""The pairing URI (docs/protocol.md, "Pairing URI"): the text of the QR code
``jonggrang tunnel pair --lite`` shows. This SDK speaks lite only: an iroh URI
(one with a ticket) is read only when it also carries lite addresses
(``addr``/``ws``); without them it raises :class:`InvalidError` saying it needs an iroh
client."""

from __future__ import annotations

import base64
import json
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
    """A parsed pairing URI: a lite one, or an iroh one that also carries lite
    addresses (``transport == "iroh"``: pair over those; the machine keeps
    ``ticket``)."""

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
    ticket: Optional[str] = None
    """iroh: the host's ticket (``jgt1…``)."""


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
    ticket: Optional[str] = None
    if get("lite") != "1":
        ticket = get("ticket")
        if ticket is None:
            raise InvalidError("pairing URI without ticket")
        if not addrs and not ws:
            raise InvalidError(
                "this pairing URI names an iroh host: it needs an iroh client (this SDK "
                "speaks lite; run `jonggrang tunnel pair --lite` on the host)"
            )
        host = get("host") or ticket_host_id(ticket)
    else:
        host = get("host")
        if host is None:
            raise InvalidError("pairing URI without host")
    if not _HEX64.fullmatch(host):
        raise InvalidError("pairing URI with a bad host")
    if not addrs and not ws:
        raise InvalidError("pairing URI without addr")
    return PairUri(
        transport="iroh" if ticket is not None else "lite",
        ticket=ticket,
        host=host.lower(),
        code=code,
        addrs=addrs,
        ws=ws,
        mode=mode,
        name=get("name"),
        expires=int(exp) if exp is not None else None,
    )


def ticket_host_id(ticket: str) -> str:
    """The host id inside an iroh ticket (``jgt1`` + base32 of the JSON
    ``EndpointAddr``, whose ``id`` is the host's ed25519 key in hex: the same
    key the lite transport authenticates). Raises :class:`InvalidError`."""
    t = ticket.strip().lower()
    if not t.startswith("jgt1"):
        raise InvalidError("not a jonggrang tunnel ticket (want jgt1…)")
    body = t[4:].upper()
    try:
        raw = base64.b32decode(body + "=" * (-len(body) % 8))
        hid = json.loads(raw).get("id")
    except (ValueError, AttributeError):
        raise InvalidError("bad ticket contents") from None
    if not isinstance(hid, str) or not _HEX64.fullmatch(hid):
        raise InvalidError("ticket without a hex host id")
    return hid.lower()
