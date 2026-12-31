import { fromHex, hex, randomBytes } from "./bytes.js";
import { JonggrangError } from "./errors.js";
import { ed25519Public } from "./noise.js";
import type { Mode } from "./proto.js";

/** The device's ed25519 key. Its public half (`id`) is what the host allowlists: keep it and reuse it. */
export class DeviceKey {
  private constructor(private seed: Uint8Array) {}

  /** A new key from the platform's cryptographic random source. */
  static generate(): DeviceKey {
    return new DeviceKey(randomBytes(32));
  }

  /** From the 32-byte secret seed (`device.key`'s bytes). */
  static fromBytes(seed: Uint8Array): DeviceKey {
    if (seed.length !== 32) throw new JonggrangError("Invalid", "a device key is 32 bytes");
    return new DeviceKey(seed.slice());
  }

  /** From the seed as 64 hex digits (the `device.key` file's text). */
  static fromHex(text: string): DeviceKey {
    let b: Uint8Array;
    try {
      b = fromHex(text);
    } catch {
      throw new JonggrangError("Invalid", "device key: not hex");
    }
    return DeviceKey.fromBytes(b);
  }

  /** The secret seed. Store it privately; never log it. */
  toBytes(): Uint8Array {
    return this.seed.slice();
  }

  toHex(): string {
    return hex(this.seed);
  }

  /** The device id: the ed25519 public key in lower-case hex. */
  get id(): string {
    return hex(ed25519Public(this.seed));
  }

  /** Keeps the seed out of logs and JSON. */
  toJSON(): string {
    return `DeviceKey(${this.id})`;
  }
}

/** A paired host, stored like an entry of jonggrang's `machines.json`. */
export interface Machine {
  /** Its label on this device. */
  name: string;
  /** The host id (ed25519 public key, lower-case hex). */
  id: string;
  /** For `lite`: the lite address; for `iroh`: the `jgt1…` ticket. */
  ticket: string;
  /** The mode the host granted. */
  mode: Mode;
  /** When it was paired (Unix seconds). */
  added: number;
  /** When the pairing expires (Unix seconds), if it does. */
  expires?: number;
  /** `lite` or `iroh`. */
  transport: string;
  /**
   * For `iroh`: lite addresses of the same host (`HOST:PORT` or
   * `ws://…/jonggrang-lite/1`), tried in order by `Client.connect` (this
   * SDK speaks lite). Absent or empty: none.
   */
  lite?: string[];
}

/**
 * Where the device key and paired hosts live. Implement the four methods
 * for your platform (a keychain, secure storage); the helpers come free.
 */
export abstract class Store {
  abstract loadKey(): Promise<Uint8Array | null>;
  abstract saveKey(seed: Uint8Array): Promise<void>;
  abstract loadMachines(): Promise<Machine[]>;
  abstract saveMachines(machines: Machine[]): Promise<void>;

  /** The stored key, created and saved on first use. */
  async loadOrCreateKey(): Promise<DeviceKey> {
    const b = await this.loadKey();
    if (b) return DeviceKey.fromBytes(b);
    const k = DeviceKey.generate();
    await this.saveKey(k.toBytes());
    return k;
  }

  /** Adds or replaces (by host id) a paired host. */
  async saveMachine(m: Machine): Promise<void> {
    const all = (await this.loadMachines()).filter((x) => x.id !== m.id);
    all.push(m);
    await this.saveMachines(all);
  }

  /** A paired host by name or id (or a unique id prefix). */
  async machine(nameOrId: string): Promise<Machine> {
    const all = await this.loadMachines();
    const hit =
      all.find((m) => m.name === nameOrId) ??
      all.find((m) => m.id === nameOrId) ??
      (() => {
        const p = all.filter((m) => nameOrId.length >= 4 && m.id.startsWith(nameOrId));
        return p.length === 1 ? p[0] : undefined;
      })();
    if (!hit) throw new JonggrangError("Invalid", `no paired machine named ${JSON.stringify(nameOrId)}`);
    return hit;
  }

  async removeMachine(nameOrId: string): Promise<void> {
    const m = await this.machine(nameOrId);
    await this.saveMachines((await this.loadMachines()).filter((x) => x.id !== m.id));
  }
}

/** Keeps everything in memory (tests, short-lived scripts). */
export class MemoryStore extends Store {
  private key: Uint8Array | null = null;
  private machines: Machine[] = [];
  async loadKey() {
    return this.key ? this.key.slice() : null;
  }
  async saveKey(seed: Uint8Array) {
    this.key = seed.slice();
  }
  async loadMachines() {
    return this.machines.map((m) => ({ ...m }));
  }
  async saveMachines(m: Machine[]) {
    this.machines = m.map((x) => ({ ...x }));
  }
}

/** Browser `localStorage` (or any Storage), under `prefix`. The page's origin can read it. */
export class LocalStorageStore extends Store {
  constructor(
    private prefix = "jonggrang",
    private storage: Storage = globalThis.localStorage,
  ) {
    super();
    if (!this.storage) throw new JonggrangError("Invalid", "no localStorage in this runtime");
  }
  async loadKey() {
    const v = this.storage.getItem(`${this.prefix}.device.key`);
    return v ? fromHex(v) : null;
  }
  async saveKey(seed: Uint8Array) {
    this.storage.setItem(`${this.prefix}.device.key`, hex(seed));
  }
  async loadMachines() {
    const v = this.storage.getItem(`${this.prefix}.machines`);
    return v ? ((JSON.parse(v) as { machines?: Machine[] }).machines ?? []) : [];
  }
  async saveMachines(machines: Machine[]) {
    this.storage.setItem(`${this.prefix}.machines`, JSON.stringify({ machines }));
  }
}

/** Browser IndexedDB, database `name`, one object store `kv`. */
export class IndexedDbStore extends Store {
  private db: Promise<IDBDatabase> | null = null;
  constructor(private name = "jonggrang") {
    super();
  }
  private open(): Promise<IDBDatabase> {
    if (!this.db) {
      const idb = globalThis.indexedDB;
      if (!idb) return Promise.reject(new JonggrangError("Invalid", "no IndexedDB in this runtime"));
      this.db = new Promise((resolve, reject) => {
        const req = idb.open(this.name, 1);
        req.onupgradeneeded = () => req.result.createObjectStore("kv");
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(new JonggrangError("Io", `IndexedDB: ${req.error?.message}`));
      });
    }
    return this.db;
  }
  private async op<T>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest): Promise<T> {
    const db = await this.open();
    return new Promise((resolve, reject) => {
      const req = f(db.transaction("kv", mode).objectStore("kv"));
      req.onsuccess = () => resolve(req.result as T);
      req.onerror = () => reject(new JonggrangError("Io", `IndexedDB: ${req.error?.message}`));
    });
  }
  async loadKey() {
    const v = await this.op<Uint8Array | undefined>("readonly", (s) => s.get("device.key"));
    return v ? new Uint8Array(v) : null;
  }
  async saveKey(seed: Uint8Array) {
    await this.op("readwrite", (s) => s.put(seed.slice(), "device.key"));
  }
  async loadMachines() {
    return (await this.op<Machine[] | undefined>("readonly", (s) => s.get("machines"))) ?? [];
  }
  async saveMachines(m: Machine[]) {
    await this.op("readwrite", (s) => s.put(m, "machines"));
  }
}
