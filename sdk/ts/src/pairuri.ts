// The pairing URI (docs/protocol.md, "Pairing URI"): the text of the QR
// code `jonggrang tunnel pair` shows. This SDK speaks lite only: an iroh URI
// (one with a ticket) is read only when it also carries lite addresses
// (`addr`/`ws`); without them it is refused with a "needs an iroh client"
// error.

import { JonggrangError } from "./errors.js";
import { DEVICE_MODES, type Mode } from "./proto.js";

/** The scheme and host every pairing URI starts with. */
export const PAIR_URI_PREFIX = "jonggrang://pair";
/** The URI version this SDK reads (`v=1`). */
export const PAIR_URI_VERSION = 1;

/**
 * A parsed pairing URI: a lite one, or an iroh one that also carries lite
 * addresses (pair over those; the machine keeps the ticket).
 */
export interface PairUri {
  transport: "lite" | "iroh";
  /** iroh: the host's ticket (`jgt1…`). */
  ticket?: string;
  /** The host id: 64 lower-case hex digits (iroh: from `host` or the ticket). */
  host: string;
  /** TCP addresses (`HOST:PORT`), in the host's order. */
  addrs: string[];
  /** WebSocket URLs (`ws://HOST:PORT/jonggrang-lite/1`). */
  ws: string[];
  /** The one-time code. */
  code: string;
  /** The mode the host offers (informational: the host decides). */
  mode?: Mode;
  /** The host's label. */
  name?: string;
  /** When the one-time code expires, Unix seconds. */
  expires?: number;
}

const bad = (msg: string) => new JonggrangError("Invalid", msg);

function decode(v: string, key: string): string {
  try {
    return decodeURIComponent(v.replace(/\+/g, " "));
  } catch {
    throw bad(`pairing URI with a bad ${key}`);
  }
}

const KEYS = new Set(["v", "ticket", "code", "mode", "name", "expires", "lite", "host"]);

/**
 * Parses a `jonggrang://pair?…` URI. Whitespace, a fragment and unknown
 * parameters are ignored; of a parameter given twice the first counts
 * (`addr` and `ws` repeat). Throws `JonggrangError` (`Invalid`), also for
 * an iroh URI, which needs an iroh client.
 */
export function parsePairUri(text: string): PairUri {
  const s = text.trim().split("#")[0];
  const n = PAIR_URI_PREFIX.length;
  if (s.slice(0, n).toLowerCase() !== PAIR_URI_PREFIX) throw bad(`not a jonggrang pairing URI (want ${PAIR_URI_PREFIX}?…)`);
  let rest = s.slice(n);
  if (rest.startsWith("/")) rest = rest.slice(1);
  if (rest !== "" && !rest.startsWith("?")) throw bad(`not a jonggrang pairing URI (want ${PAIR_URI_PREFIX}?…)`);
  const one = new Map<string, string>();
  const addrs: string[] = [];
  const ws: string[] = [];
  for (const part of rest.slice(1).split("&")) {
    if (part === "") continue;
    const i = part.indexOf("=");
    const k = i < 0 ? part : part.slice(0, i);
    const raw = i < 0 ? "" : part.slice(i + 1);
    if (k === "addr" || k === "ws") {
      const v = decode(raw, k);
      if (v !== "") (k === "addr" ? addrs : ws).push(v);
    } else if (KEYS.has(k)) {
      const v = decode(raw, k);
      if (!one.has(k)) one.set(k, v);
    }
  }
  const get = (k: string) => {
    const v = one.get(k);
    return v === undefined || v === "" ? undefined : v;
  };
  const vs = get("v");
  if (vs === undefined || !/^\d+$/.test(vs) || Number(vs) === 0) throw bad("pairing URI without a version (v=1)");
  if (Number(vs) > PAIR_URI_VERSION) {
    throw bad(`pairing URI version ${vs} is newer than this client understands (${PAIR_URI_VERSION}): update it`);
  }
  const code = get("code");
  if (code === undefined) throw bad("pairing URI without code");
  const mode = get("mode");
  if (mode !== undefined && !(DEVICE_MODES as readonly string[]).includes(mode)) throw bad("pairing URI with a bad mode");
  const exp = get("expires");
  if (exp !== undefined && !/^\d+$/.test(exp)) throw bad("pairing URI with a bad expires");
  let u: PairUri;
  if (get("lite") !== "1") {
    const ticket = get("ticket");
    if (ticket === undefined) throw bad("pairing URI without ticket");
    if (addrs.length === 0 && ws.length === 0) {
      throw bad("this pairing URI names an iroh host: it needs an iroh client (this SDK speaks lite; run `jonggrang tunnel pair --lite` on the host)");
    }
    const host = get("host") ?? ticketHostId(ticket);
    if (!/^[0-9a-fA-F]{64}$/.test(host)) throw bad("pairing URI with a bad host");
    u = { transport: "iroh", ticket, host: host.toLowerCase(), addrs, ws, code };
  } else {
    const host = get("host");
    if (host === undefined) throw bad("pairing URI without host");
    if (!/^[0-9a-fA-F]{64}$/.test(host)) throw bad("pairing URI with a bad host");
    if (addrs.length === 0 && ws.length === 0) throw bad("pairing URI without addr");
    u = { transport: "lite", host: host.toLowerCase(), addrs, ws, code };
  }
  if (mode !== undefined) u.mode = mode as Mode;
  const name = get("name");
  if (name !== undefined) u.name = name;
  if (exp !== undefined) u.expires = Number(exp);
  return u;
}

const B32 = "abcdefghijklmnopqrstuvwxyz234567";

/**
 * The host id inside an iroh ticket (`jgt1` + base32 of the JSON
 * `EndpointAddr`, whose `id` is the host's ed25519 key in hex: the same key
 * the lite transport authenticates). Throws `Invalid` for a bad ticket.
 */
export function ticketHostId(ticket: string): string {
  const t = ticket.trim().toLowerCase();
  if (!t.startsWith("jgt1")) throw bad("not a jonggrang tunnel ticket (want jgt1…)");
  const out: number[] = [];
  let acc = 0;
  let bits = 0;
  for (const ch of t.slice(4)) {
    const v = B32.indexOf(ch);
    if (v < 0) throw bad("bad ticket encoding");
    acc = (acc << 5) | v;
    bits += 5;
    if (bits >= 8) {
      bits -= 8;
      out.push((acc >> bits) & 0xff);
    }
    acc &= (1 << bits) - 1;
  }
  let id: unknown;
  try {
    id = (JSON.parse(new TextDecoder().decode(new Uint8Array(out))) as { id?: unknown }).id;
  } catch {
    throw bad("bad ticket contents");
  }
  if (typeof id !== "string" || !/^[0-9a-fA-F]{64}$/.test(id)) throw bad("ticket without a hex host id");
  return id.toLowerCase();
}
