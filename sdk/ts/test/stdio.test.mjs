// The operator over stdio against a fake `jonggrang mcp --operator`
// (test/fake-operator.mjs): no real host needed.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";
import { spawnOperator, operatorArgs } from "../dist/node.js";
import { decodePaneOutput } from "../dist/index.js";

const fake = join(dirname(fileURLToPath(import.meta.url)), "fake-operator.mjs");

function withFake(flags = []) {
  const dir = mkdtempSync(join(tmpdir(), "jg-stdio-"));
  const logPath = join(dir, "log");
  const read = () => {
    try {
      return readFileSync(logPath, "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l));
    } catch {
      return [];
    }
  };
  const open = (opts = {}) =>
    spawnOperator({
      command: process.execPath,
      args: [fake, "mcp", "--operator", "--log", logPath, ...flags],
      killAfterMs: 300,
      ...opts,
    });
  return { open, read, done: () => rmSync(dir, { recursive: true, force: true }) };
}

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

async function until(f, ms = 3000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (f()) return true;
    await sleep(20);
  }
  return f();
}

test("operatorArgs builds the command line", () => {
  assert.deepEqual(operatorArgs(), ["mcp", "--operator"]);
  assert.deepEqual(operatorArgs({ mode: "read-only", session: "s", projects: ["/a", "/b"], allowSessions: ["x"], root: "/r" }), [
    "mcp", "--operator", "--mode", "read-only", "--session", "s", "--project", "/a", "--project", "/b", "--allow-session", "x", "--root", "/r",
  ]);
  assert.deepEqual(operatorArgs({ args: ["x"], mode: "full" }), ["x"]);
});

test("stdio: initialize without the stream header, push opt-in, calls answered out of order", async () => {
  const f = withFake();
  try {
    const op = await f.open();
    assert.equal(op.mode, "read-only");
    assert.equal(op.pushEvents, true);
    assert.equal(op.paneStreams, true);
    const init = f.read().find((m) => m.method === "initialize");
    assert.deepEqual(init.params.capabilities, { experimental: { "jonggrang/events": {} } });
    const order = [];
    const slow = op.call("slow").then((v) => order.push(v));
    const fast = op.call("team_status").then((v) => order.push(v));
    await Promise.all([slow, fast]);
    assert.deepEqual(order, [{ ok: true }, "slow"]);
    op.close();
  } finally {
    f.done();
  }
});

test("stdio: push: false keeps long-polling", async () => {
  const f = withFake();
  try {
    const op = await f.open({ push: false });
    assert.equal(op.pushEvents, false);
    assert.deepEqual(f.read().find((m) => m.method === "initialize").params.capabilities, {});
    op.close();
  } finally {
    f.done();
  }
});

test("stdio: events() subscribes, yields only its pushes, keeps the cursor, unsubscribes at the end", async () => {
  const f = withFake();
  try {
    const op = (await f.open()).withProject("/p");
    const cursors = [];
    let resets = 0;
    const got = [];
    for await (const ev of op.events({ kinds: ["task", "review"], cursor: "old", onCursor: (c) => cursors.push(c), onReset: () => resets++ })) {
      got.push(ev.kind);
      if (got.length === 3) break;
    }
    assert.deepEqual(got, ["task.added", "task.done", "review.approved"]);
    assert.deepEqual(cursors, ["c1", "c2", "c3"]);
    assert.equal(resets, 1);
    const sub = f.read().find((m) => m.method === "events/subscribe");
    assert.deepEqual({ ...sub.params, subscription: undefined }, { subscription: undefined, cursor: "old", kinds: ["task", "review"], project: "/p" });
    assert.ok(await until(() => f.read().some((m) => m.method === "events/unsubscribe" && m.params.subscription === sub.params.subscription)));
    op.close();
  } finally {
    f.done();
  }
});

test("stdio: aborting a long-poll sends notifications/cancelled", async () => {
  const f = withFake();
  try {
    const op = await f.open({ push: false });
    const ac = new AbortController();
    const it = op.events({ signal: ac.signal });
    const p = it.next();
    await until(() => f.read().some((m) => m.params?.name === "events_wait"));
    ac.abort();
    assert.deepEqual(await p, { value: undefined, done: true });
    const call = f.read().find((m) => m.params?.name === "events_wait");
    assert.ok(await until(() => f.read().some((m) => m.method === "notifications/cancelled" && m.params.requestId === call.id)));
    op.close();
  } finally {
    f.done();
  }
});

test("stdio: pane stream delivers snapshot, data, resize, exit (frames before the reply kept, unknown kinds skipped)", async () => {
  const f = withFake();
  try {
    const op = await f.open();
    const s = await op.paneStream("w1:p2", { scrollbackLines: 50 });
    assert.equal(s.pane, "w1:p2");
    const evs = [];
    for await (const ev of s) evs.push(ev);
    assert.equal(evs[0].kind, "snapshot");
    assert.equal(evs[0].snapshot.cols, 80);
    assert.equal(evs[0].snapshot.screen, "$ ");
    assert.equal(evs[0].snapshot.scrollback_lines, 50);
    assert.deepEqual(evs.slice(1), [{ kind: "data", data: new Uint8Array(Buffer.from("hi\r\n")) }, { kind: "resize", cols: 100, rows: 30 }, { kind: "exit" }]);
    // Ended by the host: no unsubscribe.
    await sleep(50);
    assert.ok(!f.read().some((m) => m.method === "pane/unsubscribe"));
    op.close();
  } finally {
    f.done();
  }
});

test("stdio: pane stream lagged ends, error throws Refused, refused pane rejects", async () => {
  const f = withFake();
  try {
    const op = await f.open();
    const lag = [];
    for await (const ev of await op.paneStream("w1:lag")) lag.push(ev.kind);
    assert.deepEqual(lag, ["snapshot", "data", "resize", "lagged"]);
    const err = await op.paneStream("w1:err");
    const kinds = [];
    await assert.rejects(
      (async () => {
        for await (const ev of err) kinds.push(ev.kind);
      })(),
      (e) => e.kind === "Refused" && /candi went away/.test(e.message),
    );
    assert.deepEqual(kinds, ["snapshot", "data", "resize"]);
    await assert.rejects(op.paneStream("nope"), (e) => e.kind === "Rpc" && e.rpcCode === -32602);
    op.close();
  } finally {
    f.done();
  }
});

test("stdio: closing a live pane stream unsubscribes; closing the operator ends the stream", async () => {
  const f = withFake();
  try {
    const op = await f.open();
    const s = await op.paneStream("w1:live");
    assert.equal((await s.next()).kind, "snapshot");
    s.close();
    assert.ok(await until(() => f.read().some((m) => m.method === "pane/unsubscribe" && m.params.stream === s.stream)));
    const s2 = await op.paneStream("w1:live");
    const rest = (async () => {
      const k = [];
      for (;;) {
        const ev = await s2.next();
        if (ev === null) return k;
        k.push(ev.kind);
      }
    })();
    await sleep(50);
    op.close();
    await assert.rejects(rest, (e) => e.kind === "Closed");
  } finally {
    f.done();
  }
});

test("stdio: close kills a child that does not exit on EOF", async () => {
  const f = withFake(["--stubborn"]);
  try {
    const op = await f.open();
    const pid = f.read()[0].pid;
    assert.ok(alive(pid));
    op.close();
    assert.ok(await until(() => f.read().some((m) => m.eof)));
    assert.ok(await until(() => !alive(pid)), "killed");
    await assert.rejects(op.keepalive(), (e) => e.kind === "Closed");
  } finally {
    f.done();
  }
});

test("stdio: a failing child's exit status and stderr are in the error; a missing program is Unreachable", async () => {
  const f = withFake(["--fail"]);
  try {
    await assert.rejects(f.open(), (e) => e.kind === "Closed" && /exit status 3/.test(e.message) && /no such project/.test(e.message));
    await assert.rejects(f.open({ command: "/nonexistent/jonggrang" }), (e) => e.kind === "Unreachable" && /not found/.test(e.message));
  } finally {
    f.done();
  }
});

test("decodePaneOutput", () => {
  assert.deepEqual(decodePaneOutput({ kind: "resize", cols: 1, rows: 2 }), { kind: "resize", cols: 1, rows: 2 });
  assert.equal(decodePaneOutput({ kind: "new" }), undefined);
  assert.equal(decodePaneOutput({ kind: "snapshot" }).kind, "Protocol");
  assert.equal(decodePaneOutput({ kind: "error", message: "x" }).kind, "Refused");
});
