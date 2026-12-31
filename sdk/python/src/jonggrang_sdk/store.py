"""Device key and paired hosts on disk, in the Rust SDK's ``FileStore``
layout: ``device.key`` (the ed25519 seed as lowercase hex, 0600) and
``machines.json`` (0600) in one directory (0700). Pointed at jonggrang's
own tunnel dir it shares the device of ``jonggrang tunnel join``; use your
own directory for a separate device."""

from __future__ import annotations

import json
import os
import stat
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any, Dict, List, Optional, Union

from .errors import InvalidError
from .lite import ed25519_public


class DeviceKey:
    """An ed25519 device key. ``device_id`` (lowercase hex of the public
    key) is what the host's allowlist stores. ``repr`` never shows the seed."""

    def __init__(self, seed: bytes) -> None:
        if len(seed) != 32:
            raise InvalidError("a device key is a 32-byte seed")
        self._seed = bytes(seed)
        self.public = ed25519_public(self._seed)

    @classmethod
    def generate(cls) -> "DeviceKey":
        return cls(os.urandom(32))

    @property
    def seed(self) -> bytes:
        return self._seed

    @property
    def device_id(self) -> str:
        return self.public.hex()

    def __repr__(self) -> str:
        return f"DeviceKey(device_id={self.device_id!r})"


@dataclass
class Machine:
    """A paired host, serialised like an entry of jonggrang's
    ``machines.json``. For a lite host ``ticket`` is its lite address."""

    name: str
    id: str
    ticket: str
    mode: str
    added: int = field(default_factory=lambda: int(time.time()))
    expires: Optional[int] = None
    transport: str = "lite"
    lite: List[str] = field(default_factory=list)
    """For an iroh host: lite addresses of the same host (``HOST:PORT`` or
    ``ws://…/jonggrang-lite/1``), tried in order by ``Client.operator``."""

    @property
    def is_lite(self) -> bool:
        return self.transport == "lite"

    @property
    def lite_addrs(self) -> List[str]:
        """The lite addresses this SDK can reach the host at, in order."""
        return [self.ticket] if self.is_lite else list(self.lite)

    def to_json(self) -> Dict[str, Any]:
        d = asdict(self)
        if d["expires"] is None:
            del d["expires"]
        if not d["lite"]:
            del d["lite"]
        return d

    @classmethod
    def from_json(cls, d: Dict[str, Any]) -> "Machine":
        return cls(
            name=d["name"],
            id=d["id"],
            ticket=d["ticket"],
            mode=d["mode"],
            added=int(d.get("added", 0)),
            expires=d.get("expires"),
            transport=d.get("transport", "iroh"),
            lite=[str(a) for a in d.get("lite") or []],
        )


class MemoryStore:
    """Keeps the key and hosts in memory (tests, short-lived scripts)."""

    def __init__(self, key: Optional[DeviceKey] = None) -> None:
        self._key = key
        self._machines: List[Machine] = []

    def load_or_create_key(self) -> DeviceKey:
        if self._key is None:
            self._key = DeviceKey.generate()
        return self._key

    def machines(self) -> List[Machine]:
        return list(self._machines)

    def save_machine(self, m: Machine) -> None:
        self._machines = [x for x in self._machines if x.id != m.id and x.name != m.name]
        self._machines.append(m)

    def machine(self, query: str) -> Machine:
        return _find(self.machines(), query, "memory")

    def remove_machine(self, query: str) -> Machine:
        m = self.machine(query)
        self._machines = [x for x in self._machines if x.id != m.id]
        return m


class FileStore(MemoryStore):
    """The key and hosts in a directory (see the module docs)."""

    def __init__(self, directory: Union[str, Path]) -> None:
        super().__init__()
        self.dir = Path(directory)

    @property
    def key_path(self) -> Path:
        return self.dir / "device.key"

    @property
    def machines_path(self) -> Path:
        return self.dir / "machines.json"

    def _ensure_dir(self) -> None:
        self.dir.mkdir(parents=True, exist_ok=True, mode=0o700)

    def load_or_create_key(self) -> DeviceKey:
        """Loads ``device.key``, or creates it (0600). Refuses a key file that
        group or others can read, as ssh does."""
        p = self.key_path
        if p.exists():
            if os.name == "posix" and stat.S_IMODE(p.stat().st_mode) & 0o077:
                raise InvalidError(f"{p} is readable by others: chmod 600 it")
            text = p.read_text().strip()
            try:
                seed = bytes.fromhex(text)
            except ValueError:
                raise InvalidError(f"{p} is not hex") from None
            if len(seed) != 32:
                raise InvalidError(f"{p} is not 32 bytes")
            return DeviceKey(seed)
        key = DeviceKey.generate()
        self._ensure_dir()
        _write_private(p, (key.seed.hex() + "\n").encode())
        return key

    def machines(self) -> List[Machine]:
        try:
            text = self.machines_path.read_text()
        except FileNotFoundError:
            return []
        try:
            return [Machine.from_json(m) for m in json.loads(text).get("machines", [])]
        except (ValueError, KeyError, AttributeError) as e:
            raise InvalidError(f"{self.machines_path}: {e}") from None

    def _save(self, all_: List[Machine]) -> None:
        self._ensure_dir()
        tmp = self.dir / ".machines.json.tmp"
        text = json.dumps({"machines": [m.to_json() for m in all_]}, indent=2)
        _write_private(tmp, text.encode())
        os.replace(tmp, self.machines_path)

    def save_machine(self, m: Machine) -> None:
        """Saves ``m``, replacing a host with the same id or name."""
        rest = [x for x in self.machines() if x.id != m.id and x.name != m.name]
        self._save(rest + [m])

    def machine(self, query: str) -> Machine:
        return _find(self.machines(), query, str(self.dir))

    def remove_machine(self, query: str) -> Machine:
        m = self.machine(query)
        self._save([x for x in self.machines() if x.id != m.id])
        return m


def _find(all_: List[Machine], query: str, where: str) -> Machine:
    for m in all_:
        if query in (m.name, m.id, m.ticket):
            return m
    if len(query) >= 6:
        hits = [m for m in all_ if m.id.startswith(query)]
        if len(hits) == 1:
            return hits[0]
    raise InvalidError(f"{query!r} is not a saved machine in {where}")


def _write_private(path: Path, data: bytes) -> None:
    try:
        path.unlink()
    except FileNotFoundError:
        pass
    fd = os.open(str(path), os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as f:
        f.write(data)
