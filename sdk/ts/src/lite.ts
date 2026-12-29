import { type ByteChannel, Reader } from "./channel.js";
import { readU16, randomBytes } from "./bytes.js";
import { closeError, JonggrangError } from "./errors.js";
import { type Dialer, type LiteAddr } from "./dial.js";
import { frameMessage, Initiator, LiteError, MAX_MESSAGE, type Transport } from "./noise.js";
import { ALPN, LITE, type StreamKind } from "./proto.js";

/**
 * How the SDK reaches a host: opens one stream of a kind and returns its
 * bytes (the caller writes the `JGT\x01` header). The lite transport is
 * built in; an iroh transport (wasm) can implement the same interface.
 */
export interface ClientTransport {
  /** `"lite"`, `"iroh"`, ... */
  readonly name: string;
  open(kind: StreamKind): Promise<ByteChannel>;
}

/** Options of the lite transport. */
export interface LiteOptions {
  /** Largest record this side accepts, 1024..65535 (default 65535). */
  maxRecord?: number;
}

/** The lite transport: TCP or WebSocket with a Noise IK handshake on the device key. */
export class LiteTransport implements ClientTransport {
  readonly name = "lite";
  constructor(
    readonly addr: LiteAddr,
    private hostId: Uint8Array,
    private deviceSeed: Uint8Array,
    private dial: Dialer,
    private opts: LiteOptions = {},
  ) {}

  async open(kind: StreamKind): Promise<ByteChannel> {
    const alpn = ALPN[kind];
    if (!LITE.kinds.includes(alpn)) {
      throw new JonggrangError("Invalid", `the ${kind} stream is not served on the lite transport`);
    }
    const ch = await this.dial(this.addr);
    try {
      return await handshake(ch, this.deviceSeed, this.hostId, alpn, this.opts.maxRecord ?? MAX_MESSAGE);
    } catch (e) {
      ch.close();
      throw e;
    }
  }
}

async function readMessage(r: Reader): Promise<Uint8Array | null> {
  const len = await r.exact(2);
  if (len === null) return null;
  const n = readU16(len, 0);
  const m = await r.exact(n);
  if (m === null) throw new JonggrangError("Closed", "connection ended in a message");
  return m;
}

async function handshake(
  ch: ByteChannel,
  seed: Uint8Array,
  hostId: Uint8Array,
  alpn: string,
  maxRecord: number,
): Promise<ByteChannel> {
  let hs: Initiator;
  try {
    hs = new Initiator(seed, hostId, randomBytes(32));
  } catch (e) {
    throw new JonggrangError("Invalid", (e as Error).message, { cause: e });
  }
  const r = new Reader(ch);
  await ch.write(frameMessage(hs.hello(alpn, maxRecord)));
  const msg = await readMessage(r);
  if (msg === null) {
    throw new JonggrangError("Unreachable", "the host closed the connection during the handshake (wrong host id?)");
  }
  let t: Transport;
  try {
    t = hs.finish(msg);
  } catch (e) {
    if (e instanceof LiteError && e.code !== undefined) throw closeError(e.code, e.message);
    throw new JonggrangError("Protocol", `lite handshake: ${(e as Error).message}`, { cause: e });
  }
  return new LiteStream(ch, r, t);
}

/** The plaintext stream over lite records. */
class LiteStream implements ByteChannel {
  private closed = false;
  private writing: Promise<void> = Promise.resolve();
  constructor(
    private ch: ByteChannel,
    private r: Reader,
    private t: Transport,
  ) {}

  write(bytes: Uint8Array): Promise<void> {
    // Records carry nonces in order: serialise sealing and sending.
    const p = this.writing.then(() => {
      if (this.closed) throw new JonggrangError("Closed", "stream closed");
      return this.ch.write(this.t.sealData(bytes));
    });
    this.writing = p.catch(() => {});
    return p;
  }

  async read(): Promise<Uint8Array | null> {
    for (;;) {
      if (this.closed) return null;
      const msg = await readMessage(this.r);
      if (msg === null) {
        this.closed = true;
        return null;
      }
      let rec;
      try {
        rec = this.t.open(msg);
      } catch (e) {
        this.close();
        throw new JonggrangError("Protocol", `lite record: ${(e as Error).message}`, { cause: e });
      }
      if (rec.type === "close") {
        this.close();
        if (rec.code === 0) return null;
        throw closeError(rec.code, rec.reason);
      }
      if (rec.data.length > 0) return rec.data.slice();
    }
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.ch.close();
  }
}
