"""Blocking wrappers: the async API on a private event loop thread, for
scripts that do not use asyncio."""

from __future__ import annotations

import asyncio
import threading
from typing import Any, Awaitable, Callable, Dict, Iterator, List, Optional, Sequence, TypeVar, Union

from ._tools import SyncTools
from .client import Client
from .operator import Operator
from .store import Machine, MemoryStore
from .transport import LiteAddr

T = TypeVar("T")


class _Loop:
    def __init__(self) -> None:
        self.loop = asyncio.new_event_loop()
        self.thread = threading.Thread(target=self.loop.run_forever, daemon=True)
        self.thread.start()

    def run(self, aw: Awaitable[T], timeout: Optional[float] = None) -> T:
        fut = asyncio.run_coroutine_threadsafe(aw, self.loop)  # type: ignore[arg-type]
        return fut.result(timeout)

    def stop(self) -> None:
        self.loop.call_soon_threadsafe(self.loop.stop)
        self.thread.join(5)


class SyncOperator(SyncTools):
    """A blocking :class:`~jonggrang_sdk.operator.Operator`: every tool is a
    plain method; :meth:`events` is an ordinary iterator."""

    def __init__(self, op: Operator, loop: _Loop) -> None:
        self._op = op
        self._loop = loop

    def _run(self, aw: Awaitable[T]) -> T:
        return self._loop.run(aw)

    @property
    def server_info(self) -> Dict[str, Any]:
        return self._op.server_info

    @property
    def grant(self) -> Optional[Dict[str, Any]]:
        """What the host granted (``Operator.grant``)."""
        return self._op.grant

    @property
    def mode(self) -> Optional[str]:
        """The granted mode (``Operator.mode``)."""
        return self._op.mode

    def on_confirm_pending(self, callback: Callable[[Dict[str, Any]], None]) -> Callable[[], None]:
        """``Operator.on_confirm_pending``; the callback runs on the SDK's
        event-loop thread."""
        return self._op.on_confirm_pending(callback)

    def call_raw(self, name: str, arguments: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        return self._run(self._op.call_raw(name, arguments))

    def with_project(self, project: Optional[str]) -> "SyncOperator":
        return SyncOperator(self._op.with_project(project), self._loop)

    def call(self, name: str, arguments: Optional[Dict[str, Any]] = None) -> str:
        return self._run(self._op.call(name, arguments))

    def call_json(self, name: str, arguments: Optional[Dict[str, Any]] = None) -> Any:
        return self._run(self._op.call_json(name, arguments))

    def tools_list(self) -> List[Dict[str, Any]]:
        return self._run(self._op.tools_list())

    def keepalive(self) -> None:
        self._run(self._op.keepalive())

    def events(
        self,
        cursor: Optional[str] = None,
        kinds: Optional[Sequence[str]] = None,
        project: Optional[str] = None,
        pane: Optional[str] = None,
        timeout: int = 30,
        session: Optional[str] = None,
    ) -> Iterator[Dict[str, Any]]:
        it = self._op.events(cursor, kinds, project, pane, timeout, session).__aiter__()
        while True:
            try:
                yield self._run(it.__anext__())
            except StopAsyncIteration:
                return

    def close(self) -> None:
        self._run(self._op.close())

    def __enter__(self) -> "SyncOperator":
        return self

    def __exit__(self, *exc: Any) -> None:
        self.close()


class SyncClient:
    """A blocking :class:`~jonggrang_sdk.client.Client`."""

    def __init__(self, store: Optional[MemoryStore] = None, **kw: Any) -> None:
        self._loop = _Loop()
        self._client = Client(store, **kw)

    @classmethod
    def from_dir(cls, directory: str, **kw: Any) -> "SyncClient":
        from .store import FileStore

        return cls(FileStore(directory), **kw)

    @property
    def device_id(self) -> str:
        return self._client.device_id

    @property
    def store(self) -> MemoryStore:
        return self._client.store

    def pair_lite(
        self,
        addr: Union[str, LiteAddr],
        host_id: Union[str, bytes],
        code: str,
        name: Optional[str] = None,
        **kw: Any,
    ) -> Machine:
        return self._loop.run(self._client.pair_lite(addr, host_id, code, name, **kw))

    def pair_from_uri(self, uri: str, name: Optional[str] = None, **kw: Any) -> Machine:
        return self._loop.run(self._client.pair_from_uri(uri, name, **kw))

    def operator(self, machine: Union[str, Machine], **kw: Any) -> SyncOperator:
        return SyncOperator(self._loop.run(self._client.operator(machine, **kw)), self._loop)

    def operator_lite(
        self, addr: Union[str, LiteAddr], host_id: Union[str, bytes], **kw: Any
    ) -> SyncOperator:
        op = self._loop.run(self._client.operator_lite(addr, host_id, **kw))
        return SyncOperator(op, self._loop)

    def close(self) -> None:
        """Stops the loop thread (close operators first)."""
        self._loop.stop()

    def __enter__(self) -> "SyncClient":
        return self

    def __exit__(self, *exc: Any) -> None:
        self.close()
