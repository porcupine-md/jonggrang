"""The operator API over stdio: spawn ``jonggrang mcp --operator …`` as a
child process and speak JSON-RPC lines on its stdin/stdout (no pairing, no
tunnel). Events are pushed (``events/subscribe``) and panes are watched over
the same pipe (``pane/subscribe``).

    import asyncio
    from jonggrang_sdk import spawn_operator

    async def main():
        async with await spawn_operator(mode="read-only") as op:
            print(await op.team_status())
            async for ev in op.events(kinds=["task"]):
                print(ev)

    asyncio.run(main())
"""

from __future__ import annotations

import asyncio
from typing import List, Mapping, Optional, Sequence

from .errors import Closed, Unreachable
from .operator import Operator
from .transport import ByteStream


def operator_args(
    mode: Optional[str] = None,
    session: Optional[str] = None,
    projects: Sequence[str] = (),
    allow_sessions: Sequence[str] = (),
    root: Optional[str] = None,
) -> List[str]:
    """The argument list of ``jonggrang mcp --operator`` for these options."""
    a = ["mcp", "--operator"]
    if mode:
        a += ["--mode", mode]
    if session:
        a += ["--session", session]
    for p in projects:
        a += ["--project", p]
    for s in allow_sessions:
        a += ["--allow-session", s]
    if root:
        a += ["--root", root]
    return a


class StdioStream(ByteStream):
    """A child process's stdin/stdout as a :class:`ByteStream`. A child that
    fails ends it with :class:`Closed` carrying the exit status and the tail
    of its stderr."""

    def __init__(self, proc: "asyncio.subprocess.Process", program: str, kill_after: float = 2.0) -> None:
        self.proc = proc
        self._program = program
        self._kill_after = kill_after
        self._stderr = bytearray()
        self._closing = False
        self._stderr_task = asyncio.ensure_future(self._drain_stderr())

    async def _drain_stderr(self) -> None:
        assert self.proc.stderr is not None
        while True:
            b = await self.proc.stderr.read(4096)
            if not b:
                return
            self._stderr.extend(b)
            del self._stderr[:-2000]

    async def _failure(self) -> Optional[Closed]:
        """The child's failure once it has exited (waiting a little)."""
        try:
            code = await asyncio.wait_for(self.proc.wait(), 0.5)
        except asyncio.TimeoutError:
            return None
        if code == 0 or self._closing:
            return None
        try:
            await asyncio.wait_for(self._stderr_task, 0.5)
        except (asyncio.TimeoutError, asyncio.CancelledError):
            pass
        how = f"exit status {code}" if code >= 0 else f"signal {-code}"
        tail = self._stderr.decode("utf-8", "replace").strip()
        return Closed(f"{self._program} ended ({how})" + (f": {tail}" if tail else ""))

    async def write(self, data: bytes) -> None:
        w = self.proc.stdin
        if w is None or self._closing or w.is_closing():
            raise Closed("the operator process has ended")
        try:
            w.write(data)
            await w.drain()
        except (BrokenPipeError, ConnectionResetError) as e:
            raise (await self._failure()) or Closed(f"write to the operator process: {e}") from None

    async def read(self) -> bytes:
        assert self.proc.stdout is not None
        b = await self.proc.stdout.read(65536)
        if not b:
            err = await self._failure()
            if err is not None:
                raise err
        return b

    async def close(self) -> None:
        """Closes the child's stdin (the server then exits); kills it if it
        is still running after ``kill_after`` seconds."""
        if self._closing:
            return
        self._closing = True
        if self.proc.stdin is not None and not self.proc.stdin.is_closing():
            self.proc.stdin.close()
        if self.proc.returncode is None:
            try:
                await asyncio.wait_for(self.proc.wait(), self._kill_after)
            except asyncio.TimeoutError:
                try:
                    self.proc.kill()
                except ProcessLookupError:
                    pass
                await self.proc.wait()
        self._stderr_task.cancel()


async def spawn_operator(
    command: str = "jonggrang",
    args: Optional[Sequence[str]] = None,
    *,
    mode: Optional[str] = None,
    session: Optional[str] = None,
    projects: Sequence[str] = (),
    allow_sessions: Sequence[str] = (),
    root: Optional[str] = None,
    cwd: Optional[str] = None,
    env: Optional[Mapping[str, str]] = None,
    client_name: str = "jonggrang-sdk-python",
    push: bool = True,
    kill_after: float = 2.0,
) -> Operator:
    """The operator API of a local (or wrapped) ``jonggrang mcp --operator``:
    spawns it, runs ``initialize`` and returns the :class:`Operator`.

    ``args`` replaces the argument list built from ``mode``, ``session``,
    ``projects``, ``allow_sessions`` and ``root`` (for a wrapper such as
    ``ssh host jonggrang mcp --operator``). ``push`` (default on) opts in to
    server push, so :meth:`Operator.events` subscribes instead of
    long-polling. ``close()`` closes the child's stdin, fails pending calls
    with :class:`Closed` and kills the child if it has not exited after
    ``kill_after`` seconds."""
    argv = list(args) if args is not None else operator_args(mode, session, projects, allow_sessions, root)
    try:
        proc = await asyncio.create_subprocess_exec(
            command,
            *argv,
            stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            cwd=cwd,
            env=dict(env) if env is not None else None,
        )
    except FileNotFoundError:
        raise Unreachable(f"{command}: not found (is jonggrang on PATH?)") from None
    stream = StdioStream(proc, command, kill_after)
    return await Operator.start(stream, client_name, push=push)
