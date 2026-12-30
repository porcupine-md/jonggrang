import { type ByteChannel, Reader } from "./channel.js";
import { fromHex, utf8, utf8d } from "./bytes.js";
import { type Dialer, defaultDialer, parseLiteAddr, type LiteAddr, type WebSocketCtor } from "./dial.js";
import { JonggrangError } from "./errors.js";
import { type ClientTransport, LiteTransport, type LiteOptions } from "./lite.js";
import { Operator } from "./operator.js";
import { parsePairUri } from "./pairuri.js";
import { DEVICE_MODES, type Mode, STREAM_HEADER } from "./proto.js";
import { DeviceKey, type Machine } from "./store.js";

/** SDK version, sent as `clientInfo.version`. */
export const SDK_VERSION = "0.46.0";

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
  async pairLite(addr: string, hostId: string, code: string, name: string): Promise<Machine> {
    const t = this.liteTransport(addr, hostId);
    const ch = await t.open("pair");
    const reply = await pairOn(ch, code, name, this.opts.pairTimeoutMs ?? 300_000);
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
   * URI throws `Invalid` (it needs an iroh client).
   */
  async pairFromUri(uri: string, name: string): Promise<Machine> {
    const u = parsePairUri(uri);
    let last: unknown = new JonggrangError("Invalid", "pairing URI without an address");
    for (const a of [...u.addrs, ...u.ws]) {
      try {
        return await this.pairLite(a, u.host, u.code, name);
      } catch (e) {
        if (!(e instanceof JonggrangError) || e.kind !== "Unreachable") throw e;
        last = e;
      }
    }
    throw last;
  }

  /** Connects to a paired host. */
  async connect(machine: Machine): Promise<Session> {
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

/** The pair protocol on an open stream: header, one request line, one reply line. */
export async function pairOn(
  ch: ByteChannel,
  code: string,
  name: string,
  timeoutMs: number,
): Promise<{ ok: true; mode: string; expires?: number }> {
  const timer = setTimeout(() => ch.close(), timeoutMs);
  try {
    await ch.write(STREAM_HEADER);
    await ch.write(utf8.encode(JSON.stringify({ code, name }) + "\n"));
    const line = await new Reader(ch).line(65536);
    if (line === null) throw new JonggrangError("PairRefused", "the host closed the pairing without an answer (no approval in time?)");
    let r: { ok?: boolean; mode?: string; expires?: number; error?: string };
    try {
      r = JSON.parse(utf8d.decode(line));
    } catch (e) {
      throw new JonggrangError("Protocol", "pair: the reply is not JSON", { cause: e });
    }
    if (r.ok !== true) throw new JonggrangError("PairRefused", `pairing refused: ${r.error ?? "no reason"}`);
    return { ok: true, mode: String(r.mode), expires: r.expires ?? undefined };
  } finally {
    clearTimeout(timer);
    ch.close();
  }
}
