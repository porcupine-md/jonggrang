"""Errors, mirroring the Rust SDK's ``jonggrang_sdk::Error``.

Every error is a :class:`JonggrangError`; :attr:`JonggrangError.retryable`
is true for exactly :class:`ModeChanged`, :class:`Closed` and
:class:`Unreachable` (a new connection may work). Always show ``str(e)``,
the host's reason, to the user.
"""

from __future__ import annotations


class JonggrangError(Exception):
    """Base class of every SDK error."""

    retryable = False


class NotPaired(JonggrangError):
    """Not paired with the host, or the pairing expired: pair again."""


class Revoked(JonggrangError):
    """The host revoked this device (or its pairing expired while connected)."""


class ModeTooLow(JonggrangError):
    """The device's mode does not allow this (a write tool in read-only mode …)."""

    def __init__(self, message: str, tool: str = "") -> None:
        super().__init__(message)
        self.tool = tool


class ModeChanged(JonggrangError):
    """The host changed this device's mode while connected: reconnect."""

    retryable = True


class HostStopped(JonggrangError):
    """The host's tunnel daemon stopped: retry later with backoff."""


class Refused(JonggrangError):
    """Any other refusal by the host."""


class PairRefused(JonggrangError):
    """The pairing request was refused: wrong or used code, denied, timed out."""


class VersionMismatch(JonggrangError):
    """The host does not speak this protocol version."""


class Unreachable(JonggrangError):
    """The host could not be reached (connection refused, timeout)."""

    retryable = True


class ToolError(JonggrangError):
    """An operator tool answered ``isError: true``; ``message`` says why."""

    def __init__(self, tool: str, message: str) -> None:
        super().__init__(f"{tool}: {message}")
        self.tool = tool
        self.message = message


class RpcError(JonggrangError):
    """A JSON-RPC ``error`` from the operator server (a malformed request)."""

    def __init__(self, code: int, message: str) -> None:
        super().__init__(f"JSON-RPC error {code}: {message}")
        self.code = code
        self.message = message


class Closed(JonggrangError):
    """The connection or stream ended (closed here, lost, or timed out)."""

    retryable = True


class ProtocolError(JonggrangError):
    """The host sent something this SDK does not understand."""


class InvalidError(JonggrangError, ValueError):
    """A bad argument: host id, address, key file …"""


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


def tool_error(tool: str, message: str) -> JonggrangError:
    """The error for a tool result with ``isError: true``."""
    if "runs in read-only mode" in message:
        return ModeTooLow(message, tool)
    return ToolError(tool, message)
