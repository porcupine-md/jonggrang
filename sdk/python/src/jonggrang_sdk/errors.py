"""Errors, mirroring the Rust SDK's ``jonggrang_sdk::Error``.

Every error is a :class:`JonggrangError`; :attr:`JonggrangError.retryable`
is true for exactly :class:`ModeChanged`, :class:`Closed` and
:class:`Unreachable` (a new connection may work). Always show ``str(e)``,
the host's reason, to the user.
"""

from __future__ import annotations

import re
from typing import Optional


class JonggrangError(Exception):
    """Base class of every SDK error."""

    retryable = False
    #: A stable machine-readable code, as the Rust SDK's ``Error::code()``
    #: (``not_paired``, ``revoked``, ``mode``, ``mode_changed``, ...); for a
    #: :class:`ToolError` the host's code (``failed`` when it sent none).
    error_code = "failed"


class NotPaired(JonggrangError):
    """Not paired with the host, or the pairing expired: pair again."""

    error_code = "not_paired"


class Revoked(JonggrangError):
    """The host revoked this device (or its pairing expired while connected)."""

    error_code = "revoked"


class ModeTooLow(JonggrangError):
    """The device's mode does not allow this (a write tool in read-only mode …)."""

    error_code = "mode"

    def __init__(self, message: str, tool: str = "", code: Optional[str] = None) -> None:
        super().__init__(message)
        self.tool = tool
        self.code = code


class ModeChanged(JonggrangError):
    """The host changed this device's mode while connected: reconnect.
    :attr:`new_mode` is the new mode when the host named it."""

    retryable = True
    error_code = "mode_changed"

    @property
    def new_mode(self) -> Optional[str]:
        """The device's new mode (``mode=<mode>`` in the close reason), or
        ``None`` from a host that does not name it."""
        for w in re.split(r"[;\s]+", str(self)):
            if w.startswith("mode=") and w[5:] in ("read-only", "control", "full"):
                return w[5:]
        return None


class HostStopped(JonggrangError):
    """The host's tunnel daemon stopped: retry later with backoff."""

    error_code = "host_stopped"


class Refused(JonggrangError):
    """Any other refusal by the host."""

    error_code = "refused"


class PairRefused(JonggrangError):
    """The pairing request was refused: wrong or used code, denied, timed out."""

    error_code = "pair_refused"


class Cancelled(JonggrangError):
    """The caller cancelled the call (a pairing's ``cancel`` event)."""

    error_code = "cancelled"


class VersionMismatch(JonggrangError):
    """The host does not speak this protocol version."""

    error_code = "version_mismatch"


class Unreachable(JonggrangError):
    """The host could not be reached (connection refused, timeout)."""

    retryable = True
    error_code = "unreachable"


#: Every machine code an operator host sends as ``data.code`` (the spec's
#: ``operator.error_codes`` enum).
HOST_CODES = (
    "not_found",
    "refused",
    "confirm_denied",
    "confirm_timeout",
    "confirm_nobody",
    "not_running",
    "unsupported",
    "mode",
    "invalid_args",
    "conflict",
    "busy",
    "internal",
)

_DETAIL_TO_HOST = {
    "unknown_tool": "not_found",
    "project_not_found": "not_found",
    "no_board": "not_found",
    "out_of_scope": "refused",
    "project_ambiguous": "invalid_args",
    "bad_argument": "invalid_args",
    "rate_limited": "busy",
    "failed": "internal",
}


def host_code_of_detail(detail: str) -> str:
    """An older host's finer ``jonggrang.code`` mapped onto :data:`HOST_CODES`."""
    return _DETAIL_TO_HOST.get(detail, detail)


class ToolError(JonggrangError):
    """An operator tool answered ``isError: true``; ``message`` says why.
    ``code`` is the host's stable machine code, its ``data.code`` (one of
    :data:`HOST_CODES`: ``not_found``, ``refused``, ``invalid_args``,
    ``conflict`` ...: docs/operator-mcp.md); from an older host that sends
    only ``jonggrang.code``, that code mapped onto the same set; ``None``
    from a host that sends neither. ``detail`` is the finer
    ``jonggrang.code`` (``project_not_found``, ``out_of_scope`` ...) when
    sent."""

    def __init__(
        self, tool: str, message: str, code: Optional[str] = None, detail: Optional[str] = None
    ) -> None:
        super().__init__(f"{tool}: {message}")
        self.tool = tool
        self.message = message
        self.code = code
        self.detail = detail

    @property
    def error_code(self) -> str:  # type: ignore[override]
        return self.code or "failed"


class RpcError(JonggrangError):
    """A JSON-RPC ``error`` from the operator server (a malformed request).
    ``code`` is the JSON-RPC error number; ``host_code`` its ``data.code``
    (one of :data:`HOST_CODES`) when the host sent one, which
    ``error_code`` returns (else ``rpc``)."""

    def __init__(self, code: int, message: str, host_code: Optional[str] = None) -> None:
        super().__init__(f"JSON-RPC error {code}: {message}")
        self.code = code
        self.message = message
        self.host_code = host_code

    @property
    def error_code(self) -> str:  # type: ignore[override]
        return self.host_code or "rpc"


class Closed(JonggrangError):
    """The connection or stream ended (closed here, lost, or timed out)."""

    retryable = True
    error_code = "closed"


class ProtocolError(JonggrangError):
    """The host sent something this SDK does not understand."""

    error_code = "protocol"


class InvalidError(JonggrangError, ValueError):
    """A bad argument: host id, address, key file …"""

    error_code = "invalid"


DONE, REFUSED, REVOKED, MODE_CHANGED, SHUTDOWN = 0, 1, 2, 3, 4


def classify_close(code: int, reason: str) -> JonggrangError:
    """Maps a host close code and its reason text to a typed error."""
    reason = reason or "no reason given"
    if code == REVOKED:
        return Revoked(reason)
    if code == MODE_CHANGED:
        return ModeChanged(reason)
    if code == SHUTDOWN:
        return HostStopped(reason)
    if code == DONE:
        return Closed(reason)
    if code == REFUSED:
        r = reason.lower()
        if "not paired" in r or "pairing expired" in r:
            return NotPaired(reason)
        if any(
            s in r
            for s in ("needs mode", "need mode", "read-only devices", "runs in read-only mode")
        ):
            return ModeTooLow(reason)
        if "unknown stream kind" in r:
            return VersionMismatch(reason)
    return Refused(reason)


def tool_error(
    tool: str, message: str, detail: Optional[str] = None, host_code: Optional[str] = None
) -> JonggrangError:
    """The error for a tool result with ``isError: true``, with the host's
    codes if it sent them: ``detail`` its ``jonggrang.code``, ``host_code``
    its ``data.code``."""
    code = host_code or (host_code_of_detail(detail) if detail else None)
    if code == "mode" or "runs in read-only mode" in message:
        return ModeTooLow(message, tool, code)
    return ToolError(tool, message, code, detail)
