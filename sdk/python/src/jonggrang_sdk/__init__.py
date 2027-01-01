"""jonggrang-sdk: drive a jonggrang host from Python over the lite transport
(TCP or WebSocket with Noise): pair a device, then call every operator tool.

    import asyncio
    from jonggrang_sdk import Client

    async def main():
        c = Client.from_dir("~/.config/my-app/jonggrang")
        await c.pair_lite("192.168.1.5", HOST_ID, "ABCD-EFGH", "my script")
        # or, with the URI of the QR code: await c.pair_from_uri(URI, "my script")
        async with await c.operator(HOST_ID, project="app") as op:
            print(await op.team_status())

    asyncio.run(main())

On the same machine (or through ssh), :func:`spawn_operator` runs
``jonggrang mcp --operator`` and speaks to it over stdio, no pairing needed.
The blocking API is :class:`SyncClient`. See sdk/python/README.md.
"""

from . import _tools
from ._tools import *  # noqa: F401,F403 (TOOLS, RESULT_TYPES and the typed results)
from .client import PAIR_STATES, Client, parse_host_id, with_backoff
from .errors import (
    Cancelled,
    Closed,
    HostStopped,
    InvalidError,
    JonggrangError,
    ModeChanged,
    ModeTooLow,
    NotPaired,
    PairRefused,
    ProtocolError,
    Refused,
    Revoked,
    RpcError,
    ToolError,
    Unreachable,
    VersionMismatch,
    classify_close,
    HOST_CODES,
    host_code_of_detail,
)
from .operator import CONFIRM_PENDING, Operator, PaneEvent, PaneStream, decode_pane_output, __version__
from .pairuri import PAIR_URI_PREFIX, PAIR_URI_VERSION, PairUri, parse_pair_uri, ticket_host_id
from .stdio import StdioStream, operator_args, spawn_operator
from .store import DeviceKey, FileStore, Machine, MemoryStore
from .sync import SyncClient, SyncOperator
from .transport import ByteStream, LiteAddr, LiteStream, Link, TcpLink, WebSocketLink

__all__ = [
    "CONFIRM_PENDING",
    "Cancelled",
    "PAIR_STATES",
    "ticket_host_id",
    "TOOLS",
    "ByteStream",
    "Client",
    "Closed",
    "DeviceKey",
    "FileStore",
    "HostStopped",
    "InvalidError",
    "JonggrangError",
    "Link",
    "LiteAddr",
    "LiteStream",
    "Machine",
    "MemoryStore",
    "ModeChanged",
    "ModeTooLow",
    "NotPaired",
    "Operator",
    "PaneEvent",
    "PaneStream",
    "StdioStream",
    "decode_pane_output",
    "operator_args",
    "spawn_operator",
    "PAIR_URI_PREFIX",
    "PAIR_URI_VERSION",
    "PairUri",
    "PairRefused",
    "ProtocolError",
    "Refused",
    "Revoked",
    "RpcError",
    "SyncClient",
    "SyncOperator",
    "TcpLink",
    "ToolError",
    "Unreachable",
    "VersionMismatch",
    "WebSocketLink",
    "classify_close",
    "HOST_CODES",
    "host_code_of_detail",
    "parse_host_id",
    "parse_pair_uri",
    "with_backoff",
    "__version__",
]
__all__ += [n for n in _tools.__all__ if n not in __all__]
