/**
 * The lite transport's handshake and records: Noise_IK_25519_ChaChaPoly_SHA256
 * with prologue `jonggrang-lite/1`, on X25519 keys converted from the
 * ed25519 device and host keys. Sans-I/O; byte for byte the same as
 * jonggrang-sdk-core's `lite` module (tested against
 * sdk/c/tests/lite_vectors.txt).
 */
import { ed25519, x25519 } from "@noble/curves/ed25519.js";
import { chacha20poly1305 } from "@noble/ciphers/chacha.js";
import { sha256, sha512 } from "@noble/hashes/sha2.js";
import { hmac } from "@noble/hashes/hmac.js";
import { concat, readU16, readU32, u16be, u32be, utf8, utf8d } from "./bytes.js";
import { LITE } from "./proto.js";

const PROTOCOL_NAME = utf8.encode(LITE.noise); // exactly 32 bytes
const PROLOGUE = utf8.encode(LITE.prologue);
export const TAG_LEN = 16;
export const MAX_MESSAGE = 65535;
export const MIN_RECORD = 1024;
const RECORD_DATA = 0;
const RECORD_CLOSE = 1;

export class LiteError extends Error {
  /** Set when the host refused in its Reply: the close code. */
  readonly code?: number;
  constructor(message: string, code?: number) {
    super(message);
    this.name = "LiteError";
    this.code = code;
  }
}

// --- keys ---

/** The X25519 secret of an ed25519 seed: the clamped first half of SHA-512(seed). */
export function x25519Secret(seed: Uint8Array): Uint8Array {
  const h = sha512(seed);
  const s = h.slice(0, 32);
  h.fill(0);
  s[0]! &= 248;
  s[31]! &= 127;
  s[31]! |= 64;
  return s;
}

/** The ed25519 public key (device or host id) of a 32-byte seed. */
export function ed25519Public(seed: Uint8Array): Uint8Array {
  return ed25519.getPublicKey(seed);
}

/** The X25519 public key of an ed25519 public key; throws for an invalid or small-order point. */
export function x25519Public(edPublic: Uint8Array): Uint8Array {
  let p;
  try {
    p = ed25519.Point.fromBytes(edPublic);
  } catch {
    throw new LiteError("bad host key: not an ed25519 public key");
  }
  if (p.isSmallOrder()) throw new LiteError("bad host key: small order");
  return ed25519.utils.toMontgomery(edPublic);
}

function dh(secret: Uint8Array, pub: Uint8Array): Uint8Array {
  let out: Uint8Array;
  try {
    out = x25519.getSharedSecret(secret, pub);
  } catch {
    throw new LiteError("bad key in handshake");
  }
  if (out.every((b) => b === 0)) throw new LiteError("bad key in handshake");
  return out;
}

// --- symmetric state ---

function hkdf2(ck: Uint8Array, ikm: Uint8Array): [Uint8Array, Uint8Array] {
  const temp = hmac(sha256, ck, ikm);
  const o1 = hmac(sha256, temp, new Uint8Array([1]));
  const o2 = hmac(sha256, temp, concat(o1, new Uint8Array([2])));
  temp.fill(0);
  return [o1, o2];
}

class CipherState {
  n = 0n;
  constructor(public k: Uint8Array | null) {}

  private nonce(): Uint8Array {
    const b = new Uint8Array(12);
    new DataView(b.buffer).setBigUint64(4, this.n, true);
    return b;
  }

  encrypt(ad: Uint8Array, pt: Uint8Array): Uint8Array {
    if (!this.k) return pt.slice();
    const out = chacha20poly1305(this.k, this.nonce(), ad).encrypt(pt);
    this.n++;
    return out;
  }

  decrypt(ad: Uint8Array, ct: Uint8Array): Uint8Array {
    if (!this.k) return ct.slice();
    if (ct.length < TAG_LEN) throw new LiteError("truncated message");
    let pt: Uint8Array;
    try {
      pt = chacha20poly1305(this.k, this.nonce(), ad).decrypt(ct);
    } catch {
      throw new LiteError("decryption failed");
    }
    this.n++;
    return pt;
  }
}

class Symmetric {
  ck: Uint8Array = PROTOCOL_NAME.slice();
  h: Uint8Array = PROTOCOL_NAME.slice();
  cs = new CipherState(null);
  constructor() {
    this.mixHash(PROLOGUE);
  }
  mixHash(data: Uint8Array): void {
    this.h = sha256(concat(this.h, data));
  }
  mixKey(ikm: Uint8Array): void {
    const [ck, k] = hkdf2(this.ck, ikm);
    this.ck = ck;
    this.cs = new CipherState(k);
  }
  encryptAndHash(pt: Uint8Array): Uint8Array {
    const ct = this.cs.encrypt(this.h, pt);
    this.mixHash(ct);
    return ct;
  }
  decryptAndHash(ct: Uint8Array): Uint8Array {
    const pt = this.cs.decrypt(this.h, ct);
    this.mixHash(ct);
    return pt;
  }
  split(): [CipherState, CipherState] {
    const [k1, k2] = hkdf2(this.ck, new Uint8Array(0));
    return [new CipherState(k1), new CipherState(k2)];
  }
}

// --- payloads ---

export interface Hello {
  deviceId: Uint8Array;
  maxRecord: number;
  alpn: string;
}

export function encodeHello(h: Hello): Uint8Array {
  if (h.maxRecord < MIN_RECORD || h.maxRecord > MAX_MESSAGE) throw new LiteError("hello: max record out of range");
  const alpn = utf8.encode(h.alpn);
  return concat(new Uint8Array([LITE.helloVersion]), h.deviceId, u16be(h.maxRecord), new Uint8Array([alpn.length]), alpn);
}

export function decodeHello(b: Uint8Array): Hello {
  if (b.length < 36 || b[0] !== LITE.helloVersion) throw new LiteError("malformed hello");
  const len = b[35]!;
  if (b.length < 36 + len) throw new LiteError("malformed hello");
  const maxRecord = readU16(b, 33);
  if (maxRecord < MIN_RECORD) throw new LiteError("malformed hello");
  return { deviceId: b.slice(1, 33), maxRecord, alpn: utf8d.decode(b.subarray(36, 36 + len)) };
}

export interface Reply {
  code: number;
  maxRecord: number;
  reason: string;
}

export function encodeReply(r: Reply): Uint8Array {
  return concat(u32be(r.code), u16be(r.maxRecord), utf8.encode(r.reason));
}

export function decodeReply(b: Uint8Array): Reply {
  if (b.length < 6) throw new LiteError("malformed reply");
  const r = { code: readU32(b, 0), maxRecord: readU16(b, 4), reason: utf8d.decode(b.subarray(6)) };
  if (r.code === 0 && r.maxRecord < MIN_RECORD) throw new LiteError("malformed reply");
  return r;
}

// --- handshake ---

/** The device's side of the handshake. */
export class Initiator {
  private sym = new Symmetric();
  private s: Uint8Array;
  private rs: Uint8Array;
  private e: Uint8Array;
  private deviceId: Uint8Array;
  private maxRecord = MIN_RECORD;

  /** `ephemeral`: 32 fresh random bytes, never reused. */
  constructor(deviceSeed: Uint8Array, hostId: Uint8Array, ephemeral: Uint8Array) {
    if (deviceSeed.length !== 32 || hostId.length !== 32 || ephemeral.length !== 32) {
      throw new LiteError("keys must be 32 bytes");
    }
    this.rs = x25519Public(hostId);
    this.sym.mixHash(this.rs);
    this.s = x25519Secret(deviceSeed);
    this.e = ephemeral.slice();
    this.deviceId = ed25519Public(deviceSeed);
  }

  /** Message 1 (`-> e, es, s, ss`) with the Hello for `alpn`. */
  hello(alpn: string, maxRecord: number): Uint8Array {
    const payload = encodeHello({ deviceId: this.deviceId, maxRecord, alpn });
    this.maxRecord = maxRecord;
    const ePub = x25519.getPublicKey(this.e);
    this.sym.mixHash(ePub);
    this.sym.mixKey(dh(this.e, this.rs));
    const sCt = this.sym.encryptAndHash(x25519.getPublicKey(this.s));
    this.sym.mixKey(dh(this.s, this.rs));
    return concat(ePub, sCt, this.sym.encryptAndHash(payload));
  }

  /** Reads message 2 (`<- e, ee, se`). Throws a LiteError with `code` when refused. */
  finish(msg: Uint8Array): Transport {
    if (msg.length < 32 + TAG_LEN) throw new LiteError("truncated reply");
    const re = msg.slice(0, 32);
    this.sym.mixHash(re);
    this.sym.mixKey(dh(this.e, re));
    this.sym.mixKey(dh(this.s, re));
    const reply = decodeReply(this.sym.decryptAndHash(msg.subarray(32)));
    this.s.fill(0);
    this.e.fill(0);
    if (reply.code !== 0) throw new LiteError(reply.reason, reply.code);
    const [send, recv] = this.sym.split();
    return new Transport(send, recv, reply.maxRecord, this.maxRecord, this.sym.h);
  }
}

/** The host's side of the handshake (for tests and local hosts). */
export class Responder {
  private sym = new Symmetric();
  private s: Uint8Array;
  private e: Uint8Array;
  private re: Uint8Array = new Uint8Array(32);
  private rs: Uint8Array = new Uint8Array(32);
  private peerMax = MIN_RECORD;

  constructor(hostSeed: Uint8Array, ephemeral: Uint8Array) {
    this.s = x25519Secret(hostSeed);
    this.sym.mixHash(x25519.getPublicKey(this.s));
    this.e = ephemeral.slice();
  }

  readHello(msg: Uint8Array): Hello {
    if (msg.length < 32 + 32 + TAG_LEN + TAG_LEN) throw new LiteError("truncated hello");
    this.re = msg.slice(0, 32);
    this.sym.mixHash(this.re);
    this.sym.mixKey(dh(this.s, this.re));
    this.rs = this.sym.decryptAndHash(msg.subarray(32, 32 + 32 + TAG_LEN));
    this.sym.mixKey(dh(this.s, this.rs));
    const hello = decodeHello(this.sym.decryptAndHash(msg.subarray(32 + 32 + TAG_LEN)));
    const expect = x25519Public(hello.deviceId);
    if (expect.length !== this.rs.length || expect.some((b, i) => b !== this.rs[i])) {
      throw new LiteError("device id does not match the handshake key");
    }
    this.peerMax = hello.maxRecord;
    return hello;
  }

  reply(r: Reply): { message: Uint8Array; transport: Transport | null } {
    const payload = encodeReply(r);
    const ePub = x25519.getPublicKey(this.e);
    this.sym.mixHash(ePub);
    this.sym.mixKey(dh(this.e, this.re));
    this.sym.mixKey(dh(this.e, this.rs));
    const message = concat(ePub, this.sym.encryptAndHash(payload));
    if (r.code !== 0) return { message, transport: null };
    const [recv, send] = this.sym.split();
    return { message, transport: new Transport(send, recv, this.peerMax, r.maxRecord, this.sym.h) };
  }
}

// --- transport ---

export type LiteRecord = { type: "data"; data: Uint8Array } | { type: "close"; code: number; reason: string };

/** The encrypted channel after the handshake. */
export class Transport {
  constructor(
    private send: CipherState,
    private recv: CipherState,
    /** Largest message the peer accepts. */
    readonly sendMax: number,
    /** Largest message this side accepts. */
    readonly recvMax: number,
    /** The handshake hash, the same on both sides. */
    readonly handshakeHash: Uint8Array,
  ) {}

  /** Most stream bytes one record carries. */
  get maxData(): number {
    return this.sendMax - TAG_LEN - 1;
  }

  private sealOne(type: number, body: Uint8Array): Uint8Array {
    const len = 1 + body.length + TAG_LEN;
    if (len > this.sendMax) throw new LiteError(`record too large (${len})`);
    return concat(u16be(len), this.send.encrypt(new Uint8Array(0), concat(new Uint8Array([type]), body)));
  }

  /** `data` as length-prefixed records, split at `maxData`. */
  sealData(data: Uint8Array): Uint8Array {
    const parts: Uint8Array[] = [];
    for (let o = 0; o < data.length; o += this.maxData) {
      parts.push(this.sealOne(RECORD_DATA, data.subarray(o, o + this.maxData)));
    }
    return concat(...parts);
  }

  /** A length-prefixed close record. */
  sealClose(code: number, reason: string): Uint8Array {
    let r = utf8.encode(reason);
    const max = this.maxData - 4;
    if (r.length > max) r = utf8.encode(utf8d.decode(r.subarray(0, max)).replace(/�$/, ""));
    return this.sealOne(RECORD_CLOSE, concat(u32be(code), r.subarray(0, max)));
  }

  /** Decrypts one message (without its length prefix). */
  open(msg: Uint8Array): LiteRecord {
    if (msg.length > this.recvMax) throw new LiteError(`record too large (${msg.length})`);
    const pt = this.recv.decrypt(new Uint8Array(0), msg);
    if (pt[0] === RECORD_DATA) return { type: "data", data: pt.subarray(1) };
    if (pt[0] === RECORD_CLOSE && pt.length >= 5) {
      return { type: "close", code: readU32(pt, 1), reason: utf8d.decode(pt.subarray(5)) };
    }
    throw new LiteError("malformed record");
  }
}

/** `[len u16 BE][msg]`. */
export function frameMessage(msg: Uint8Array): Uint8Array {
  if (msg.length > MAX_MESSAGE) throw new LiteError("message too large");
  return concat(u16be(msg.length), msg);
}
