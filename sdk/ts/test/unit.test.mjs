// Unit tests: constants against the spec, lite vectors byte for byte,
// every spec tool has a typed method, addresses, keys and stores.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, statSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import * as sdk from "../dist/index.js";
import { FileStore } from "../dist/node.js";

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, "../../..");
const spec = JSON.parse(readFileSync(join(repo, "docs/api/jonggrang-api.json"), "utf8"));
const hexOf = (b) => Buffer.from(b).toString("hex");
const bytes = (h) => new Uint8Array(Buffer.from(h, "hex"));

test("constants match protocol in the spec", () => {
  const p = spec.protocol;
  assert.equal(hexOf(sdk.STREAM_HEADER), p.stream_header.bytes_hex);
  for (const k of p.stream_kinds) {
    if (k.name in sdk.ALPN) assert.equal(sdk.ALPN[k.name], k.alpn);
  }
  assert.equal(sdk.ALPN.operator, p.operator_stream.alpn);
  assert.equal(sdk.ALPN.pair, p.pairing.alpn);
  assert.equal(sdk.ALPN.term, p.term_stream.alpn);
  for (const c of p.close_codes) assert.equal(sdk.CLOSE[c.name], c.code, c.name);
  assert.deepEqual([...sdk.DEVICE_MODES], p.device_modes);
  assert.equal(sdk.LITE.defaultPort, p.lite.default_port);
  assert.equal(sdk.LITE.websocketPath, p.lite.websocket_path);
  assert.equal(sdk.LITE.noise, p.lite.noise);
  assert.equal(sdk.LITE.prologue, p.lite.prologue);
  assert.equal(sdk.LITE.helloVersion, p.lite.hello_version);
  assert.deepEqual([sdk.LITE.minRecord, sdk.LITE.maxRecord], p.lite.max_record_range);
  assert.equal(sdk.LITE.handshakeTimeoutSecs, p.lite.handshake_timeout_secs);
  assert.deepEqual([...sdk.LITE.kinds].sort(), [...p.lite.kinds].sort());
  assert.equal(sdk.MAX_LINE_BYTES, p.operator_stream.max_line_bytes);
  assert.deepEqual([...sdk.MCP_VERSIONS], spec.operator.rpc.protocolVersions);
  assert.equal(sdk.OPERATOR_SERVER_NAME, spec.operator.rpc.serverName);
});

test("every spec tool has a typed method", () => {
  const camel = (s) => s.replace(/_([a-z0-9])/g, (_, c) => c.toUpperCase());
  const names = spec.operator.tools.map((t) => t.name);
  assert.ok(names.length > 40);
  assert.deepEqual([...sdk.TOOL_NAMES], names);
  for (const t of spec.operator.tools) {
    const m = camel(t.name);
    assert.equal(typeof sdk.Operator.prototype[m], "function", `${t.name} -> ${m}`);
    assert.equal(sdk.TOOL_INFO[t.name].json, t.result.content === "json", t.name);
  }
});

test("lite handshake matches sdk/c/tests/lite_vectors.txt byte for byte", () => {
  const v = {};
  for (const l of readFileSync(join(repo, "sdk/c/tests/lite_vectors.txt"), "utf8").split("\n")) {
    if (l && !l.startsWith("#")) {
      const [k, x] = l.split("=");
      v[k] = x;
    }
  }
  const { noise } = sdk;
  assert.equal(hexOf(noise.ed25519Public(bytes(v.device_seed))), v.device_id);
  assert.equal(hexOf(noise.ed25519Public(bytes(v.host_seed))), v.host_id);
  assert.equal(hexOf(noise.x25519Secret(bytes(v.device_seed))), v.device_x25519_secret);
  assert.equal(hexOf(noise.x25519Public(bytes(v.host_id))), v.host_x25519_public);
  assert.equal(hexOf(new TextEncoder().encode(sdk.ALPN.operator)), v.alpn);

  const dev = new noise.Initiator(bytes(v.device_seed), bytes(v.host_id), bytes(v.device_ephemeral));
  const hello = dev.hello(sdk.ALPN.operator, 2048);
  assert.equal(hexOf(hello), v.hello);
  const host = new noise.Responder(bytes(v.host_seed), bytes(v.host_ephemeral));
  const h = host.readHello(hello);
  assert.equal(h.alpn, sdk.ALPN.operator);
  assert.equal(h.maxRecord, 2048);
  const { message, transport: ht } = host.reply({ code: 0, maxRecord: 4096, reason: "" });
  assert.equal(hexOf(message), v.reply);
  const dt = dev.finish(message);
  assert.equal(hexOf(dt.handshakeHash), v.handshake_hash);
  assert.equal(hexOf(ht.handshakeHash), v.handshake_hash);

  const devRec = dt.sealData(bytes(v.device_data_plain));
  assert.equal(hexOf(devRec), v.device_data_record);
  const got = ht.open(devRec.subarray(2));
  assert.equal(hexOf(got.data), v.device_data_plain);
  const hostRec = ht.sealData(bytes(v.host_data_plain));
  assert.equal(hexOf(hostRec), v.host_data_record);
  assert.equal(hexOf(dt.open(hostRec.subarray(2)).data), v.host_data_plain);
  const close = ht.sealClose(2, "revoked by the host");
  assert.equal(hexOf(close), v.host_close_record);
  assert.deepEqual(dt.open(close.subarray(2)), { type: "close", code: 2, reason: "revoked by the host" });

  // A refusal on the same keys.
  const dev2 = new noise.Initiator(bytes(v.device_seed), bytes(v.host_id), bytes(v.device_ephemeral));
  const m1 = dev2.hello(sdk.ALPN.operator, 2048);
  const host2 = new noise.Responder(bytes(v.host_seed), bytes(v.host_ephemeral));
  host2.readHello(m1);
  const refused = host2.reply({ code: 1, maxRecord: 1024, reason: "not paired" });
  assert.equal(hexOf(refused.message), v.refused_reply);
  assert.equal(refused.transport, null);
  assert.throws(() => dev2.finish(refused.message), (e) => e.code === 1 && e.message === "not paired");
});

test("records split at the peer's max record and tamper fails", () => {
  const { noise } = sdk;
  const ds = new Uint8Array(32).fill(7);
  const hs = new Uint8Array(32).fill(9);
  const dev = new noise.Initiator(ds, noise.ed25519Public(hs), crypto.getRandomValues(new Uint8Array(32)));
  const host = new noise.Responder(hs, crypto.getRandomValues(new Uint8Array(32)));
  host.readHello(dev.hello(sdk.ALPN.pair, 1024));
  const { message, transport: ht } = host.reply({ code: 0, maxRecord: 1024, reason: "" });
  const dt = dev.finish(message);
  const big = new Uint8Array(5000).map((_, i) => i & 0xff);
  const wire = dt.sealData(big);
  const parts = [];
  for (let o = 0; o < wire.length; ) {
    const n = (wire[o] << 8) | wire[o + 1];
    assert.ok(n <= 1024);
    parts.push(...ht.open(wire.subarray(o + 2, o + 2 + n)).data);
    o += 2 + n;
  }
  assert.deepEqual(new Uint8Array(parts), big);
  const bad = ht.sealData(new Uint8Array([1, 2, 3]));
  bad[5] ^= 1;
  assert.throws(() => dt.open(bad.subarray(2)));
  assert.throws(() => new noise.Initiator(ds, new Uint8Array(32), new Uint8Array(32)));
});

test("lite addresses", () => {
  const p = sdk.parseLiteAddr;
  assert.deepEqual(p("192.168.1.5"), { scheme: "tcp", host: "192.168.1.5", port: 7394, text: "192.168.1.5:7394" });
  assert.equal(p("tcp://h:1").text, "h:1");
  assert.equal(p("ws://h:9/jonggrang-lite/1").text, "ws://h:9/jonggrang-lite/1");
  assert.equal(p("ws://h").text, "ws://h:7394/jonggrang-lite/1");
  assert.equal(p("[::1]:80").host, "::1");
  assert.throws(() => p("ws://h/other"), (e) => e.kind === "Invalid");
  assert.throws(() => p("http://h"), (e) => e.kind === "Invalid");
  assert.throws(() => p("h:99999"), (e) => e.kind === "Invalid");
});

test("errors mirror the Rust SDK", () => {
  const k = (c, r) => sdk.closeError(c, r).kind;
  assert.equal(k(1, "not paired"), "NotPaired");
  assert.equal(k(1, "this device's pairing expired; pair it again"), "NotPaired");
  assert.equal(k(1, "unknown stream kind"), "VersionMismatch");
  assert.equal(k(1, "the term stream needs mode control"), "ModeTooLow");
  assert.equal(k(2, "revoked by the host"), "Revoked");
  assert.equal(k(3, "x"), "ModeChanged");
  assert.equal(k(4, "x"), "HostStopped");
  assert.equal(k(0, ""), "Closed");
  assert.equal(sdk.toolError("task_add", "refused: this operator server runs in read-only mode").kind, "ModeTooLow");
  assert.equal(sdk.toolError("x", "denied").kind, "Tool");
  const retry = ["ModeChanged", "Closed", "Unreachable"];
  for (const kind of ["NotPaired", "Revoked", "ModeTooLow", "ModeChanged", "HostStopped", "PairRefused", "Unreachable", "Tool", "Rpc", "Protocol", "Closed", "Invalid", "Io"]) {
    assert.equal(new sdk.JonggrangError(kind, "m").retryable, retry.includes(kind), kind);
  }
});

test("device key and file store", async () => {
  const dir = mkdtempSync(join(tmpdir(), "jg-ts-store-"));
  try {
    const s = new FileStore(join(dir, "store"));
    const k = await s.loadOrCreateKey();
    assert.match(k.id, /^[0-9a-f]{64}$/);
    assert.equal((await new FileStore(join(dir, "store")).loadOrCreateKey()).id, k.id, "the key is reused");
    assert.equal(statSync(join(dir, "store/device.key")).mode & 0o777, 0o600);
    assert.equal(statSync(join(dir, "store")).mode & 0o777, 0o700);
    assert.equal(JSON.stringify({ k }).includes(k.toHex()), false, "the seed stays out of JSON");
    const m = { name: "work", id: "ab".repeat(32), ticket: "127.0.0.1:7394", mode: "control", added: 1, transport: "lite" };
    await s.saveMachine(m);
    await s.saveMachine({ ...m, mode: "full" });
    assert.deepEqual(await s.loadMachines(), [{ ...m, mode: "full" }]);
    assert.equal((await s.machine("work")).mode, "full");
    assert.equal(statSync(join(dir, "store/machines.json")).mode & 0o777, 0o600);
    await assert.rejects(s.machine("nope"), (e) => e.kind === "Invalid");
    const mem = new sdk.MemoryStore();
    assert.equal((await mem.loadOrCreateKey()).id, (await mem.loadOrCreateKey()).id);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the generated file is up to date with the spec", async () => {
  const { execFileSync } = await import("node:child_process");
  execFileSync(process.execPath, [join(here, "../scripts/gen.mjs"), "--check"], { stdio: "pipe" });
});

test("pairing URI vectors (shared with the Rust, Python and C SDKs)", () => {
  const v = JSON.parse(readFileSync(join(repo, "docs/api/pair-uri-vectors.json"), "utf8"));
  for (const c of v.valid) {
    if (c.want.transport === "iroh") {
      assert.throws(() => sdk.parsePairUri(c.uri), (e) => e.kind === "Invalid" && /needs an iroh client/.test(e.message), c.about);
      continue;
    }
    const u = sdk.parsePairUri(c.uri);
    const w = c.want;
    assert.equal(u.transport, "lite", c.about);
    assert.equal(u.host, w.host, c.about);
    assert.deepEqual(u.addrs, w.addrs, c.about);
    assert.deepEqual(u.ws, w.ws, c.about);
    assert.equal(u.code, w.code, c.about);
    assert.equal(u.mode ?? null, w.mode, c.about);
    assert.equal(u.name ?? null, w.name, c.about);
    assert.equal(u.expires ?? null, w.expires, c.about);
    for (const a of [...u.addrs, ...u.ws]) sdk.parseLiteAddr(a);
  }
  for (const c of v.invalid) {
    assert.throws(() => sdk.parsePairUri(c.uri), (e) => e.kind === "Invalid" && !/needs an iroh client/.test(e.message), c.about);
  }
});

test("pairFromUri tries every address and reports the host unreachable", async () => {
  const c = new sdk.Client(sdk.DeviceKey.generate());
  const host = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";
  await assert.rejects(
    c.pairFromUri(`jonggrang://pair?v=1&lite=1&host=${host}&addr=127.0.0.1:1&addr=127.0.0.1:2&code=A`, "t"),
    (e) => e.kind === "Unreachable" && /127\.0\.0\.1:2/.test(e.message),
  );
});
