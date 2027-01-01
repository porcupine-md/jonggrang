import { type ByteChannel, Reader } from "./channel.js";
import { fromHex, utf8, utf8d } from "./bytes.js";
import { type Dialer, defaultDialer, parseLiteAddr, type LiteAddr, type WebSocketCtor } from "./dial.js";
import { JonggrangError } from "./errors.js";
import { type ClientTransport, LiteTransport, type LiteOptions } from "./lite.js";
import { Operator } from "./operator.js";
import { parsePairUri } from "./pairuri.js";
import { DEVICE_MODES, type Mode, STREAM_HEADER } from "./proto.js";
import { DeviceKey, type Machine } from "./store.js";
import type { StreamKind } from "./proto.js";

/**
 * Where a pairing is (`PairOptions.onProgress`): `connecting` (dialing the
 * host), `waiting_for_approval` (the request is sent; the host user
 * decides), then `approved`, `denied` (the host refused: wrong or used
 * code, the user said no) or `expired` (no answer in time, or the code
 * expired). A cancelled pairing reports nothing more.
 */
export type PairProgress =
  | { state: "connecting"; addr: string }
  | { state: "waiting_for_approval" }
  | { state: "approved"; mode: string }
  | { state: "denied"; reason: string }
  | { state: "expired"; reason: string };

/** Options of `pairLite` / `pairFromUri`. */
export interface PairOptions {
  /** Called as the pairing moves on. */
  onProgress?: (p: PairProgress) => void;
  /** Aborting it cancels the pairing: the stream closes and the call throws `Cancelled`. */
  signal?: AbortSignal;
}

/** SDK version, sent as `clientInfo.version`. */
export const SDK_VERSION = "0.53.1";

export interface ClientOptions {
  /** `clientInfo.name` in `initialize`: shown in the host's confirm prompts and log. */
  clientName?: string;
  /** Opens byte channels to lite addresses (default: node:net for TCP, WebSocket for ws://). */
  dial?: Dialer;
  /** The WebSocket constructor for ws:// addresses (default: the global one). */
  WebSocket?: WebSocketCtor;
  /** Lite transport options. */
  lite?: LiteOptions;
  /** How long `pairLite` waits for the host user's answer (default 5 minutes). */
  pairTimeoutMs?: number;
}

function hostKey(hostId: string): Uint8Array {
  let b: Uint8Array;
  try {
    b = fromHex(hostId);
  } catch {
    b = new Uint8Array(0);
  }
  if (b.length !== 32) throw new JonggrangError("Invalid", "the host id is 64 hex digits (`jonggrang tunnel pair --lite` prints it)");
  return b;
}

/** A connection to one host: opens operator streams on it. */
export class Session {
  constructor(
    private t: ClientTransport,
    private client: { name: string; version: string },
    /** The host id. */
    readonly hostId: string,
  ) {}

  /** `lite` (or the plugged-in transport's name). */
  get transport(): string {
    return this.t.name;
  }

  /** A new operator stream (each runs its own operator server on the host, in the device's mode). */
  async operator(): Promise<Operator> {
    const ch = await this.t.open("operator");
    return Operator.open(ch, this.client);
  }
}

/** The device's view of jonggrang hosts. */
export class Client {
  private dial: Dialer;
  private info: { name: string; version: string };

  constructor(
    readonly key: DeviceKey,
    private opts: ClientOptions = {},
  ) {
    this.dial = opts.dial ?? defaultDialer(opts.WebSocket);
    this.info = { name: opts.clientName ?? "jonggrang-sdk-ts", version: SDK_VERSION };
  }

  /** The lite transport to `addr` for host `hostId`. */
  liteTransport(addr: string | LiteAddr, hostId: string): LiteTransport {
    const a = typeof addr === "string" ? parseLiteAddr(addr) : addr;
    return new LiteTransport(a, hostKey(hostId), this.key.toBytes(), this.dial, this.opts.lite);
  }

  /**
   * Pairs over lite: `addr` and `hostId` as `jonggrang tunnel pair --lite`
   * printed them, with its one-time `code`. Waits for the host user to
   * approve. Store the returned Machine.
   */
  async pairLite(addr: string, hostId: string, code: string, name: string, opts: PairOptions = {}): Promise<Machine> {
    const t = this.liteTransport(addr, hostId);
    const cancelled = () => new JonggrangError("Cancelled", "pairing cancelled");
    if (opts.signal?.aborted) throw cancelled();
    report(opts, { state: "connecting", addr: t.addr.text });
    const ch = await t.open("pair");
    if (opts.signal?.aborted) {
      ch.close();
      throw cancelled();
    }
    const reply = await pairOn(ch, code, name, this.opts.pairTimeoutMs ?? 300_000, opts);
    const mode = reply.mode as Mode;
    if (!DEVICE_MODES.includes(mode)) throw new JonggrangError("Protocol", `pair: unknown mode ${JSON.stringify(reply.mode)}`);
    const m: Machine = {
      name,
      id: hostId.toLowerCase(),
      ticket: t.addr.text,
      mode,
      added: Math.floor(Date.now() / 1000),
      transport: "lite",
    };
    if (typeof reply.expires === "number") m.expires = reply.expires;
    return m;
  }

  /**
   * Pairs with the host a pairing URI names: the `jonggrang://pair?…` text
   * of the QR code `jonggrang tunnel pair --lite` shows. Tries its TCP
   * addresses, then its WebSocket URLs, in order, moving on only while one
   * is unreachable (the code is one-time, so a refusal ends it). An iroh
   * URI that carries lite addresses pairs over those and returns an `iroh`
   * machine (its ticket, plus the addresses in `lite`); one without throws
   * `Invalid` (it needs an iroh client).
   */
  async pairFromUri(uri: string, name: string, opts: PairOptions = {}): Promise<Machine> {
    const u = parsePairUri(uri);
    let last: unknown = new JonggrangError("Invalid", "pairing URI without an address");
    const all = [...u.addrs, ...u.ws];
    for (const a of all) {
      try {
        const m = await this.pairLite(a, u.host, u.code, name, opts);
        if (u.transport === "iroh" && u.ticket !== undefined) {
          m.transport = "iroh";
          m.ticket = u.ticket;
          m.lite = all;
        }
        return m;
      } catch (e) {
        if (!(e instanceof JonggrangError) || e.kind !== "Unreachable") throw e;
        last = e;
      }
    }
    throw last;
  }

  /** Connects to a paired host. */
  async connect(machine: Machine): Promise<Session> {
    if (machine.transport !== "lite" && machine.lite && machine.lite.length > 0) {
      const ts = machine.lite.map((a) => this.liteTransport(a, machine.id));
      return new Session(new FallbackTransport(ts), this.info, machine.id.toLowerCase());
    }
    if (machine.transport !== "lite") {
      throw new JonggrangError("Invalid", `machine ${machine.name} is reached over ${machine.transport}; this SDK speaks lite (iroh in wasm comes later): use connectWith`);
    }
    return this.connectLite(machine.ticket, machine.id);
  }

  /** Connects over lite without a stored Machine. */
  async connectLite(addr: string, hostId: string): Promise<Session> {
    return new Session(this.liteTransport(addr, hostId), this.info, hostId.toLowerCase());
  }

  /** A session over any transport (such as a future iroh one). */
  connectWith(transport: ClientTransport, hostId: string): Session {
    return new Session(transport, this.info, hostId.toLowerCase());
  }
}

function report(opts: PairOptions, p: PairProgress): void {
  try {
    opts.onProgress?.(p);
  } catch {
    // A callback's error is its own.
  }
}

/** A host refusal that means the code or the wait ran out, not a no. */
function isExpiry(reason: string): boolean {
  const r = reason.toLowerCase();
  return r.includes("timed out") || r.includes("expired");
}

/**
 * The pair protocol on an open stream: header, one request line, one reply
 * line. `opts` reports progress from `waiting_for_approval` on and cancels.
 */
export async function pairOn(
  ch: ByteChannel,
  code: string,
  name: string,
  timeoutMs: number,
  opts: PairOptions = {},
): Promise<{ ok: true; mode: string; expires?: number }> {
  let timedOut = false;
  let cancelled = false;
  const timer = setTimeout(() => {
    timedOut = true;
    ch.close();
  }, timeoutMs);
  const onAbort = () => {
    cancelled = true;
    ch.close();
  };
  opts.signal?.addEventListener("abort", onAbort, { once: true });
  const refused = (reason: string, kind: "PairRefused" | "Protocol" = "PairRefused", cause?: unknown) => {
    report(opts, isExpiry(reason) ? { state: "expired", reason } : { state: "denied", reason });
    return new JonggrangError(kind, kind === "Protocol" ? reason : `pairing refused: ${reason}`, { cause });
  };
  try {
    if (opts.signal?.aborted) throw new JonggrangError("Cancelled", "pairing cancelled");
    let line: Uint8Array | null;
    try {
      await ch.write(STREAM_HEADER);
      await ch.write(utf8.encode(JSON.stringify({ code, name }) + "\n"));
      report(opts, { state: "waiting_for_approval" });
      line = await new Reader(ch).line(65536);
    } catch (e) {
      if (cancelled) throw new JonggrangError("Cancelled", "pairing cancelled", { cause: e });
      if (timedOut) throw refused(`no answer from the host in ${timeoutMs} ms (timed out)`);
      throw e;
    }
    if (cancelled) throw new JonggrangError("Cancelled", "pairing cancelled");
    if (timedOut) throw refused(`no answer from the host in ${timeoutMs} ms (timed out)`);
    if (line === null) throw refused("the host closed the pairing without an answer (no approval in time?)");
    let r: { ok?: boolean; mode?: string; expires?: number; error?: string };
    try {
      r = JSON.parse(utf8d.decode(line));
    } catch (e) {
      throw new JonggrangError("Protocol", "pair: the reply is not JSON", { cause: e });
    }
    if (r.ok !== true) throw refused(r.error ?? "no reason");
    report(opts, { state: "approved", mode: String(r.mode) });
    return { ok: true, mode: String(r.mode), expires: r.expires ?? undefined };
  } finally {
    clearTimeout(timer);
    opts.signal?.removeEventListener("abort", onAbort);
    ch.close();
  }
}

/**
 * Several lite addresses of one host: each stream opens on the one that
 * worked last, moving on to the next only while one is unreachable.
 */
class FallbackTransport implements ClientTransport {
  readonly name = "lite";
  private first = 0;
  constructor(private ts: LiteTransport[]) {}

  async open(kind: StreamKind): Promise<ByteChannel> {
    let last: unknown;
    for (let i = 0; i < this.ts.length; i++) {
      const j = (this.first + i) % this.ts.length;
      try {
        const ch = await this.ts[j].open(kind);
        this.first = j;
        return ch;
      } catch (e) {
        if (!(e instanceof JonggrangError) || e.kind !== "Unreachable") throw e;
        last = e;
      }
    }
    throw last;
  }
}
