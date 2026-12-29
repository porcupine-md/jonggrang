import { JonggrangError } from "./errors.js";

/**
 * An ordered, reliable byte stream: a TCP socket, a WebSocket's binary
 * messages, or (after the lite handshake) a stream's plaintext bytes.
 * A transport you plug in (such as iroh in wasm, later) hands out these.
 */
export interface ByteChannel {
  /** Sends bytes. */
  write(bytes: Uint8Array): Promise<void>;
  /** The next chunk, or `null` at the end of the stream. */
  read(): Promise<Uint8Array | null>;
  /** Ends the stream (idempotent). */
  close(): void;
}

/** A queue that turns push callbacks (socket events) into `read()` calls. */
export class Inbox {
  private chunks: Uint8Array[] = [];
  private waiters: { resolve: (v: Uint8Array | null) => void; reject: (e: unknown) => void }[] = [];
  private ended = false;
  private error: unknown = null;

  push(chunk: Uint8Array): void {
    if (this.ended) return;
    const w = this.waiters.shift();
    if (w) w.resolve(chunk);
    else this.chunks.push(chunk);
  }

  end(error?: unknown): void {
    if (this.ended) return;
    this.ended = true;
    if (error !== undefined) this.error = error;
    for (const w of this.waiters.splice(0)) {
      if (this.error !== null) w.reject(this.error);
      else w.resolve(null);
    }
  }

  read(): Promise<Uint8Array | null> {
    const c = this.chunks.shift();
    if (c) return Promise.resolve(c);
    if (this.ended) return this.error !== null ? Promise.reject(this.error) : Promise.resolve(null);
    return new Promise((resolve, reject) => this.waiters.push({ resolve, reject }));
  }
}

/** Reads exact-length pieces and lines out of a ByteChannel. */
export class Reader {
  private buf = new Uint8Array(0);
  private eof = false;
  constructor(private ch: ByteChannel) {}

  private async fill(): Promise<boolean> {
    if (this.eof) return false;
    const c = await this.ch.read();
    if (c === null) {
      this.eof = true;
      return false;
    }
    const n = new Uint8Array(this.buf.length + c.length);
    n.set(this.buf);
    n.set(c, this.buf.length);
    this.buf = n;
    return true;
  }

  /** Exactly `n` bytes, or `null` at a clean end before the first byte. */
  async exact(n: number): Promise<Uint8Array | null> {
    while (this.buf.length < n) {
      if (!(await this.fill())) {
        if (this.buf.length === 0) return null;
        throw new JonggrangError("Closed", "stream ended in the middle of a message");
      }
    }
    const out = this.buf.slice(0, n);
    this.buf = this.buf.slice(n);
    return out;
  }

  /** One line without its `\n`, or `null` at the end. */
  async line(max: number): Promise<Uint8Array | null> {
    for (let from = 0; ; ) {
      const i = this.buf.indexOf(10, from);
      if (i >= 0) {
        const out = this.buf.slice(0, i);
        this.buf = this.buf.slice(i + 1);
        return out;
      }
      from = this.buf.length;
      if (this.buf.length > max) throw new JonggrangError("Protocol", `line longer than ${max} bytes`);
      if (!(await this.fill())) {
        if (this.buf.length === 0) return null;
        const out = this.buf;
        this.buf = new Uint8Array(0);
        return out;
      }
    }
  }
}
