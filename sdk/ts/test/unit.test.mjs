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
      if (!/[?&](addr|ws)=/.test(c.uri)) {
        assert.throws(() => sdk.parsePairUri(c.uri), (e) => e.kind === "Invalid" && /needs an iroh client/.test(e.message), c.about);
        continue;
      }
      const u = sdk.parsePairUri(c.uri);
      assert.equal(u.transport, "iroh", c.about);
      assert.equal(u.ticket, c.want.ticket, c.about);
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

// --- op-connection-info mirror: codes, grant, confirms, pair progress, lite addrs ---

const TICKET =
  "jgt1pmrgszbchirgkyjume3ggnrtmuzdsyzvgiygcytfmy2tkmbxmiytgmtfmm2wmojzgu2donzwmfswezlcmu3weojsgqzdczlfme3dsmjugq3gimrsmmrcyitbmrshe4zchjnxwissmvwgc6jchirgq5duobztulzpmv2wgmjngexhezlmmf4s43rqfzuxe33ifvrwc3tboj4s42lsn5uc43djnzvs4lzcpuwhwisjoarduirrgayc4mjqgexdcmbsfyytamz2gqytmnbrej6sy6zcjfyceorcge4telrrgy4c4mjogiztunbrgy2dcit5fr5seslqei5cewzsgaydcotemi4duobvmeztuorymezgkortg4ydunztgm2f2oruge3dimjcpvox2";
const TICKET_HOST = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";

/** A ByteChannel whose far side is `serve(line, push)`, called per JSON line after the header. */
function fakeChannel(serve) {
  const inbox = new sdk.Inbox();
  let buf = Buffer.alloc(0);
  let header = false;
  const ch = {
    closed: false,
    async write(b) {
      buf = Buffer.concat([buf, Buffer.from(b)]);
      if (!header && buf.length >= 4) {
        header = true;
        buf = buf.subarray(4);
      }
      let i;
      while ((i = buf.indexOf(10)) >= 0) {
        const line = buf.subarray(0, i).toString();
        buf = buf.subarray(i + 1);
        serve(JSON.parse(line), (obj) => inbox.push(new TextEncoder().encode(JSON.stringify(obj) + "\n")));
      }
    },
    read: () => inbox.read(),
    close() {
      ch.closed = true;
      inbox.end();
    },
  };
  return ch;
}

test("errorCode, toolCode and newMode mirror the Rust SDK's Error::code / new_mode", () => {
  const e = sdk.closeError(3, "mode changed by the host; reconnect; mode=read-only");
  assert.equal(e.errorCode, "mode_changed");
  assert.equal(e.newMode, "read-only");
  assert.equal(sdk.closeError(3, "mode changed by the host; reconnect").newMode, undefined);
  assert.equal(sdk.closeError(2, "mode=full").newMode, undefined);
  assert.equal(sdk.closeError(2, "x").errorCode, "revoked");
  const t = sdk.toolError("task_get", "no task x", "not_found");
  assert.equal(t.kind, "Tool");
  assert.equal(t.errorCode, "not_found");
  assert.equal(t.toolCode, "not_found");
  assert.equal(sdk.toolError("x", "y").errorCode, "failed");
  const m = sdk.toolError("x", "y", "mode");
  assert.equal(m.kind, "ModeTooLow");
  assert.equal(m.errorCode, "mode");
  assert.equal(new sdk.JonggrangError("Cancelled", "c").errorCode, "cancelled");
});

test("operator: grant from initialize, jonggrang.code on refusals, confirm_pending notifications", async () => {
  const ch = fakeChannel((m, push) => {
    if (m.method === "initialize") {
      push({
        jsonrpc: "2.0",
        id: m.id,
        result: {
          protocolVersion: m.params.protocolVersion,
          serverInfo: { name: "jonggrang" },
          jonggrang: { mode: "control", session: "s", projects: [], sessions: [], candi_call: false, confirm_timeout: 60 },
        },
      });
    } else if (m.method === "tools/call" && m.params.name === "pane_send") {
      push({ jsonrpc: "2.0", method: "notifications/jonggrang/confirm_pending", params: { id: "c1", request: m.id, tool: "pane_send", why: "types", secs: 60 } });
      push({ jsonrpc: "2.0", id: m.id, result: { content: [{ type: "text", text: "pane_send refused: denied by the user" }], isError: true, jonggrang: { code: "confirm_denied", confirm: { id: "c1", outcome: "denied" } } } });
    } else if (m.method === "tools/call" && m.params.name === "host_info") {
      push({ jsonrpc: "2.0", id: m.id, result: { content: [{ type: "text", text: '{"host":"h","version":"1"}' }] } });
    }
  });
  const op = await sdk.Operator.open(ch, { name: "t", version: "0" });
  assert.equal(op.mode, "control");
  assert.equal(op.grant.confirm_timeout, 60);
  const seen = [];
  const off = op.onConfirmPending((c) => seen.push(c));
  await assert.rejects(op.call("pane_send", { pane: "1", text: "x" }), (e) => e.kind === "Tool" && e.errorCode === "confirm_denied");
  assert.equal(seen.length, 1);
  assert.equal(seen[0].id, "c1");
  assert.equal(seen[0].tool, "pane_send");
  off();
  const raw = await op.callRaw("pane_send", {});
  assert.equal(raw.jonggrang.confirm.id, "c1");
  assert.equal(seen.length, 1);
  assert.equal(typeof op.hostInfo, "function");
  assert.deepEqual(await op.hostInfo(), { host: "h", version: "1" });
  op.close();
});

test("data.code: the stable host code wins, older hosts map jonggrang.code, JSON-RPC errors carry it", async () => {
  assert.deepEqual([...sdk.HOST_CODES], spec.operator.error_codes.enum);
  const t = sdk.toolError("task_get", "no project b in this operator's scope", "project_not_found", "not_found");
  assert.equal(t.errorCode, "not_found");
  assert.equal(t.hostCode, "not_found");
  assert.equal(t.toolCode, "project_not_found");
  for (const [d, want] of [["out_of_scope", "refused"], ["bad_argument", "invalid_args"], ["failed", "internal"], ["rate_limited", "busy"], ["confirm_nobody", "confirm_nobody"]]) {
    const e = sdk.toolError("t", "x", d);
    assert.equal(e.errorCode, want, d);
    assert.ok(sdk.HOST_CODES.includes(e.errorCode));
  }
  assert.equal(sdk.toolError("t", "x", undefined, "mode").kind, "ModeTooLow");
  const ch = fakeChannel((m, push) => {
    if (m.method === "initialize") push({ jsonrpc: "2.0", id: m.id, result: { protocolVersion: m.params.protocolVersion, serverInfo: { name: "jonggrang" } } });
    else if (m.method === "tools/call") push({ jsonrpc: "2.0", id: m.id, result: { content: [{ type: "text", text: "session dev already exists" }], isError: true, data: { code: "conflict" }, jonggrang: { code: "failed" } } });
    else push({ jsonrpc: "2.0", id: m.id, error: { code: -32601, message: `method not found: ${m.method}`, data: { code: "not_found" } } });
  });
  const op = await sdk.Operator.open(ch, { name: "t", version: "0" });
  await assert.rejects(op.call("session_create", { name: "dev" }), (e) => e.kind === "Tool" && e.errorCode === "conflict" && e.toolCode === "failed" && e.message === "session dev already exists");
  await assert.rejects(op.request("nope/nope", {}), (e) => e.kind === "Rpc" && e.rpcCode === -32601 && e.errorCode === "not_found");
  op.close();
});

test("operator from an older host: no grant, codes fall back to failed", async () => {
  const ch = fakeChannel((m, push) => {
    if (m.method === "initialize") push({ jsonrpc: "2.0", id: m.id, result: { protocolVersion: m.params.protocolVersion, serverInfo: { name: "old" } } });
    else if (m.method === "tools/call") push({ jsonrpc: "2.0", id: m.id, result: { content: [{ type: "text", text: "nope" }], isError: true } });
  });
  const op = await sdk.Operator.open(ch, { name: "t", version: "0" });
  assert.equal(op.mode, undefined);
  assert.equal(op.grant, undefined);
  await assert.rejects(op.call("task_get", { id: "x" }), (e) => e.errorCode === "failed");
  op.close();
});

test("pairOn reports progress: waiting, approved / denied / expired", async () => {
  const run = async (reply, timeoutMs = 5000) => {
    const states = [];
    const ch = fakeChannel((m, push) => reply && push(reply));
    const p = sdk.pairOn(ch, "C", "n", timeoutMs, { onProgress: (s) => states.push(s) });
    return { p, states };
  };
  let r = await run({ ok: true, mode: "control" });
  assert.equal((await r.p).mode, "control");
  assert.deepEqual(r.states.map((s) => s.state), ["waiting_for_approval", "approved"]);
  r = await run({ ok: false, error: "denied by the host user" });
  await assert.rejects(r.p, (e) => e.kind === "PairRefused" && e.errorCode === "pair_refused");
  assert.deepEqual(r.states.map((s) => s.state), ["waiting_for_approval", "denied"]);
  assert.equal(r.states[1].reason, "denied by the host user");
  r = await run({ ok: false, error: "the code expired" });
  await assert.rejects(r.p, (e) => e.kind === "PairRefused");
  assert.equal(r.states[1].state, "expired");
  r = await run(null, 50);
  await assert.rejects(r.p, (e) => e.kind === "PairRefused" && /timed out/.test(e.message));
  assert.equal(r.states[1].state, "expired");
});

test("pairOn cancels on abort: Cancelled, stream closed", async () => {
  const states = [];
  const ch = fakeChannel(() => {});
  const ac = new AbortController();
  const p = sdk.pairOn(ch, "C", "n", 60_000, { onProgress: (s) => states.push(s), signal: ac.signal });
  await new Promise((r) => setTimeout(r, 10));
  ac.abort();
  await assert.rejects(p, (e) => e.kind === "Cancelled" && e.errorCode === "cancelled");
  assert.ok(ch.closed);
  assert.deepEqual(states.map((s) => s.state), ["waiting_for_approval"]);
  const c = new sdk.Client(sdk.DeviceKey.generate());
  await assert.rejects(
    c.pairLite("127.0.0.1:1", TICKET_HOST, "C", "n", { signal: AbortSignal.abort() }),
    (e) => e.kind === "Cancelled",
  );
});

test("iroh pairing URI with lite addrs: host from the ticket; without them it needs an iroh client", async () => {
  assert.equal(sdk.ticketHostId(TICKET), TICKET_HOST);
  assert.throws(() => sdk.ticketHostId("jgt1!!"), (e) => e.kind === "Invalid");
  const u = sdk.parsePairUri(`jonggrang://pair?v=1&ticket=${TICKET}&addr=127.0.0.1:1&ws=ws://127.0.0.1:2/jonggrang-lite/1&code=A&mode=control`);
  assert.equal(u.transport, "iroh");
  assert.equal(u.ticket, TICKET);
  assert.equal(u.host, TICKET_HOST);
  assert.deepEqual(u.addrs, ["127.0.0.1:1"]);
  assert.deepEqual(u.ws, ["ws://127.0.0.1:2/jonggrang-lite/1"]);
  const h = "ab".repeat(32);
  assert.equal(sdk.parsePairUri(`jonggrang://pair?v=1&ticket=${TICKET}&host=${h}&addr=127.0.0.1:1&code=A`).host, h);
  assert.throws(() => sdk.parsePairUri(`jonggrang://pair?v=1&ticket=${TICKET}&code=A`), /needs an iroh client/);
  const states = [];
  const c = new sdk.Client(sdk.DeviceKey.generate());
  await assert.rejects(
    c.pairFromUri(`jonggrang://pair?v=1&ticket=${TICKET}&addr=127.0.0.1:1&addr=127.0.0.1:2&code=A`, "t", { onProgress: (s) => states.push(s) }),
    (e) => e.kind === "Unreachable",
  );
  assert.deepEqual(states.map((s) => s.addr), ["127.0.0.1:1", "127.0.0.1:2"]);
});

test("connect: an iroh machine with lite addrs is reached over them, in order", async () => {
  const dialed = [];
  const dial = async (a) => {
    dialed.push(a.text);
    throw new sdk.JonggrangError("Unreachable", `host unreachable: ${a.text}`);
  };
  const c = new sdk.Client(sdk.DeviceKey.generate(), { dial });
  const m = { name: "m", id: TICKET_HOST, ticket: TICKET, mode: "control", added: 0, transport: "iroh", lite: ["127.0.0.1:7", "127.0.0.1:8"] };
  const s = await c.connect(m);
  assert.equal(s.transport, "lite");
  await assert.rejects(s.operator(), (e) => e.kind === "Unreachable");
  assert.deepEqual(dialed, ["127.0.0.1:7", "127.0.0.1:8"]);
  await assert.rejects(c.connect({ ...m, lite: [] }), (e) => e.kind === "Invalid");
  const store = new sdk.MemoryStore();
  await store.saveMachine(m);
  assert.deepEqual((await store.machine("m")).lite, m.lite);
});

// A result fits a spec result.schema: required keys, types, nested objects.
function fits(v, s, at = "$") {
  const types = Array.isArray(s.type) ? s.type : s.type ? [s.type] : [];
  const is = (t) =>
    t === "null" ? v === null
    : t === "array" ? Array.isArray(v)
    : t === "object" ? v !== null && typeof v === "object" && !Array.isArray(v)
    : t === "integer" ? Number.isInteger(v)
    : typeof v === t;
  assert.ok(types.length === 0 || types.some(is), `${at}: ${JSON.stringify(v)} is not ${types}`);
  if (Array.isArray(v) && s.items) v.forEach((x, i) => fits(x, s.items, `${at}[${i}]`));
  if (v && typeof v === "object" && s.properties) {
    for (const k of s.required ?? []) assert.ok(k in v, `${at}: missing ${k}`);
    for (const [k, sub] of Object.entries(s.properties)) if (k in v) fits(v[k], sub, `${at}.${k}`);
  }
}

test("typed results: recorded responses decode for every tool with a result schema", async () => {
  const recorded = JSON.parse(
    readFileSync(join(here, "../../../crates/jonggrang-sdk/tests/data/typed_results.json"), "utf8"),
  );
  class Fake extends sdk.ToolMethods {
    async callTool(name) {
      return JSON.parse(JSON.stringify(recorded[name]));
    }
  }
  const op = new Fake();
  const camel = (s) => s.replace(/_([a-z0-9])/g, (_, c) => c.toUpperCase());
  let n = 0;
  for (const t of spec.operator.tools) {
    if (!t.result.schema) continue;
    n++;
    assert.ok(recorded[t.name], `${t.name}: no recorded result`);
    const r = await op[camel(t.name)]({});
    fits(r, t.result.schema, t.name);
    fits(t.result.example, t.result.schema, `${t.name} example`);
  }
  assert.equal(n, 13);
  const pong = await op.ping();
  assert.equal(typeof pong.server_time_ms, "number");
  const files = await op.filesList();
  assert.equal(files.entries[0].type, "file");
  assert.equal(files.next_offset, 2);
  const st = await op.gitStatus();
  assert.equal(st.staged[0].from, "src/a.txt");
  assert.equal(st.branch, null);
  const d = await op.gitDiff();
  assert.deepEqual(d.files[0].hunks[0].lines, [" one", "+two"]);
  const h = await op.hostInfo();
  assert.equal(h.uptime_secs, null);
  assert.equal(h.harnesses[1].logged_in, "unknown");
  const m = await op.sessionMove({ target: "work" });
  assert.equal(m.moved, "started");
  const k = await op.sessionKill({ session: "client" });
  assert.equal(k.deleted, true);
  assert.equal(k.session.name, "client");
});
