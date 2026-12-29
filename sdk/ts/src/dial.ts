import { type ByteChannel, Inbox } from "./channel.js";
import { JonggrangError } from "./errors.js";
import { LITE } from "./proto.js";

/** A parsed lite address: `HOST[:PORT]`, `tcp://HOST[:PORT]` or `ws[s]://HOST[:PORT]/jonggrang-lite/1`. */
export interface LiteAddr {
  scheme: "tcp" | "ws" | "wss";
  host: string;
  port: number;
  /** The text form, as stored in a Machine's `ticket`. */
  text: string;
}

export function parseLiteAddr(s: string): LiteAddr {
  const t = s.trim();
  const bad = () => new JonggrangError("Invalid", `not a lite address: ${JSON.stringify(s)} (HOST[:PORT], tcp://HOST[:PORT] or ws://HOST[:PORT]${LITE.websocketPath})`);
  const m = /^(?:(tcp|ws|wss):\/\/)?(\[[0-9a-fA-F:.]+\]|[^:/\s[\]]+)(?::(\d+))?(\/.*)?$/.exec(t);
  if (!m) throw bad();
  const scheme = (m[1] ?? "tcp") as LiteAddr["scheme"];
  const host = m[2]!.replace(/^\[|\]$/g, "");
  const port = m[3] ? Number(m[3]) : LITE.defaultPort;
  if (!(port > 0 && port < 65536)) throw bad();
  const path = m[4];
  if (scheme === "tcp" && path) throw bad();
  if (scheme !== "tcp" && path && path !== LITE.websocketPath) throw bad();
  const h = host.includes(":") ? `[${host}]` : host;
  const text = scheme === "tcp" ? `${h}:${port}` : `${scheme}://${h}:${port}${LITE.websocketPath}`;
  return { scheme, host, port, text };
}

/** Opens a byte channel to a lite address. */
export type Dialer = (addr: LiteAddr) => Promise<ByteChannel>;

/** A WebSocket constructor (the browser's, Node >= 22's or Deno's global, or the `ws` package's). */
export type WebSocketCtor = new (url: string) => WebSocket;

/** Dials `ws://` and `wss://` addresses over a WebSocket. */
export function dialWebSocket(addr: LiteAddr, ctor?: WebSocketCtor, timeoutMs = 10_000): Promise<ByteChannel> {
  const WS = ctor ?? (globalThis as { WebSocket?: WebSocketCtor }).WebSocket;
  if (!WS) {
    return Promise.reject(
      new JonggrangError("Invalid", "no WebSocket in this runtime: pass one (e.g. the `ws` package) as options.WebSocket"),
    );
  }
  const url = addr.scheme === "tcp" ? `ws://${addr.text}${LITE.websocketPath}` : addr.text;
  return new Promise((resolve, reject) => {
    let ws: WebSocket;
    try {
      ws = new WS(url);
    } catch (e) {
      reject(new JonggrangError("Unreachable", `WebSocket ${url}: ${String(e)}`, { cause: e }));
      return;
    }
    ws.binaryType = "arraybuffer";
    const inbox = new Inbox();
    let open = false;
    const timer = setTimeout(() => {
      ws.close();
      reject(new JonggrangError("Unreachable", `WebSocket ${url}: timed out`));
    }, timeoutMs);
    ws.onopen = () => {
      open = true;
      clearTimeout(timer);
      resolve({
        write: async (b) => {
          if (ws.readyState !== 1) throw new JonggrangError("Closed", "WebSocket closed");
          ws.send(b);
        },
        read: () => inbox.read(),
        close: () => ws.close(),
      });
    };
    ws.onmessage = (ev: MessageEvent) => {
      const d = ev.data;
      if (d instanceof ArrayBuffer) inbox.push(new Uint8Array(d));
      else if (ArrayBuffer.isView(d)) inbox.push(new Uint8Array(d.buffer, d.byteOffset, d.byteLength));
      else inbox.end(new JonggrangError("Protocol", "text WebSocket message on the lite transport"));
    };
    ws.onerror = () => {
      if (!open) {
        clearTimeout(timer);
        reject(new JonggrangError("Unreachable", `WebSocket ${url}: connection failed`));
      }
      inbox.end();
    };
    ws.onclose = () => inbox.end();
  });
}

/** Dials `tcp` addresses with `node:net` (Node, Bun and Deno). */
export async function dialTcp(addr: LiteAddr, timeoutMs = 10_000): Promise<ByteChannel> {
  const modName = "node:net";
  let net: typeof import("node:net");
  try {
    net = (await import(/* @vite-ignore */ modName)) as typeof import("node:net");
  } catch {
    throw new JonggrangError("Invalid", "TCP needs node:net (Node, Bun or Deno); in a browser use a ws:// address");
  }
  return new Promise((resolve, reject) => {
    const sock = net.connect({ host: addr.host, port: addr.port });
    const inbox = new Inbox();
    let connected = false;
    sock.setNoDelay(true);
    sock.setTimeout(timeoutMs, () => {
      if (!connected) {
        sock.destroy();
        reject(new JonggrangError("Unreachable", `tcp ${addr.text}: timed out`));
      }
    });
    sock.on("connect", () => {
      connected = true;
      sock.setTimeout(0);
      resolve({
        write: (b) =>
          new Promise<void>((res, rej) => {
            if (sock.destroyed) return rej(new JonggrangError("Closed", "connection closed"));
            sock.write(b, (e) => (e ? rej(new JonggrangError("Closed", `write: ${e.message}`)) : res()));
          }),
        read: () => inbox.read(),
        close: () => sock.destroy(),
      });
    });
    sock.on("data", (d: Uint8Array) => inbox.push(new Uint8Array(d.buffer, d.byteOffset, d.byteLength)));
    sock.on("end", () => inbox.end());
    sock.on("close", () => inbox.end());
    sock.on("error", (e: Error) => {
      if (!connected) reject(new JonggrangError("Unreachable", `tcp ${addr.text}: ${e.message}`, { cause: e }));
      inbox.end();
    });
  });
}

/** The default dialer: TCP through node:net, WebSocket through the global (or given) WebSocket. */
export function defaultDialer(ws?: WebSocketCtor): Dialer {
  return (addr) => (addr.scheme === "tcp" ? dialTcp(addr) : dialWebSocket(addr, ws));
}
