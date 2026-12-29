// Integration test against a real host: the tunnel daemon in-process
// (crates/jg-tunnel/examples/lite_host.rs: relays off, lite on 127.0.0.1:0),
// running the built `jonggrang` for operator streams. Everything lives in a
// sandbox HOME/XDG dir; candi and jonggrang session variables are dropped,
// so the user's real config and session are never touched. (Agents may not
// run `jonggrang tunnel up`; the host helper is the same daemon.)
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { createInterface } from "node:readline";
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync, chmodSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { Client, DeviceKey, JonggrangError } from "../dist/index.js";

const here = dirname(fileURLToPath(import.meta.url));
const repo = realpathSync(join(here, "../../.."));
const jonggrang = join(repo, "target/debug/jonggrang");
const hostBin = join(repo, "target/debug/examples/lite_host");

/** The lite host: JSON lines out, commands in. */
class Host {
  constructor(base) {
    this.base = base;
    this.events = [];
    this.waiters = [];
  }

  async start() {
    const b = this.base;
    const home = join(b, "home");
    const dirs = { HOME: home, XDG_CONFIG_HOME: join(home, ".config"), XDG_DATA_HOME: join(home, ".local/share"), XDG_STATE_HOME: join(home, ".local/state"), XDG_CACHE_HOME: join(home, ".cache"), XDG_RUNTIME_DIR: join(b, "run"), TMPDIR: join(b, "tmp") };
    for (const d of Object.values(dirs)) mkdirSync(d, { recursive: true, mode: 0o700 });
    // An allowlist: no candi/jonggrang session variables, no user dirs.
    const vars = { ...dirs };
    for (const k of ["PATH", "LANG", "LC_ALL", "USER", "LOGNAME", "SHELL", "TERM"]) {
      if (process.env[k] !== undefined) vars[k] = process.env[k];
    }
    // The operator server runs from the sandbox dir, never this repository.
    const exe = join(b, "host-jonggrang");
    writeFileSync(exe, `#!/bin/sh\ncd '${b}' || exit 1\nexec '${jonggrang}' "$@"\n`);
    chmodSync(exe, 0o755);
    this.project = join(b, "proj");
    mkdirSync(join(this.project, ".jonggrang"), { recursive: true });
    this.project = realpathSync(this.project);
    this.vars = vars;
    this.exe = exe;

    // A private candi server for events_wait (its default session lives in
    // the sandbox dirs). Debug candi uses `candi-dev`, jg-runtime `candi`.
    for (const d of [dirs.XDG_CONFIG_HOME, dirs.XDG_STATE_HOME]) {
      mkdirSync(join(d, "candi-dev"), { recursive: true });
      symlinkSync("candi-dev", join(d, "candi"));
    }
    const sock = join(dirs.XDG_CONFIG_HOME, "candi", "candi.sock");
    this.candi = spawn(exe, ["runtime", "server"], { cwd: b, env: vars, stdio: ["ignore", "ignore", "ignore"] });
    for (let i = 0; !existsSync(sock); i++) {
      if (i > 150 || this.candi.exitCode !== null) throw new Error(`candi server did not start (${sock})`);
      await new Promise((r) => setTimeout(r, 100));
    }

    this.proc = spawn(hostBin, ["--dir", join(b, "tunnel"), "--exe", exe, "--project", this.project], {
      cwd: b,
      env: vars,
      stdio: ["pipe", "pipe", "inherit"],
    });
    this.proc.on("exit", () => this.push({ event: "exit" }));
    createInterface({ input: this.proc.stdout }).on("line", (l) => {
      try {
        this.push(JSON.parse(l));
      } catch {
        this.push({ event: "garbage", line: l });
      }
    });
    const ready = await this.next("ready");
    this.addr = ready.addr;
    this.hostId = ready.host_id;
  }

  push(ev) {
    const i = this.waiters.findIndex((w) => w.pred(ev));
    if (i >= 0) this.waiters.splice(i, 1)[0].resolve(ev);
    else this.events.push(ev);
  }

  /** The next event named `name` (or an `error`/`exit`, which fail). */
  next(name, ms = 120_000) {
    const pred = (e) => e.event === name || e.event === "error" || e.event === "exit";
    const i = this.events.findIndex(pred);
    const p =
      i >= 0
        ? Promise.resolve(this.events.splice(i, 1)[0])
        : new Promise((resolve, reject) => {
            const w = { pred, resolve };
            this.waiters.push(w);
            setTimeout(() => {
              this.waiters = this.waiters.filter((x) => x !== w);
              reject(new Error(`lite host: no ${name} in ${ms} ms`));
            }, ms).unref();
          });
    return p.then((e) => {
      if (e.event !== name) throw new Error(`lite host: wanted ${name}, got ${JSON.stringify(e)}`);
      return e;
    });
  }

  async cmd(line, answer) {
    this.proc.stdin.write(line + "\n");
    return this.next(answer);
  }

  async stop() {
    if (this.proc && this.proc.exitCode === null) {
      const gone = new Promise((r) => this.proc.once("exit", r));
      this.proc.stdin.end("quit\n");
      const t = setTimeout(() => this.proc.kill("SIGKILL"), 10_000);
      await gone;
      clearTimeout(t);
    }
    if (this.candi && this.candi.exitCode === null) {
      const gone = new Promise((r) => this.candi.once("exit", r));
      try {
        execFileSync(this.exe, ["runtime", "server", "stop"], { cwd: this.base, env: this.vars, stdio: "ignore", timeout: 10_000 });
      } catch {
        // killed below
      }
      const t = setTimeout(() => this.candi.kill("SIGKILL"), 5_000);
      await gone;
      clearTimeout(t);
    }
  }
}

let base;
let host;

before(async () => {
  assert.ok(existsSync(jonggrang), `build jonggrang first: cargo build -p jg-cli (${jonggrang})`);
  execFileSync("cargo", ["build", "-q", "-p", "jg-tunnel", "--example", "lite_host"], { cwd: repo, stdio: "inherit" });
  base = realpathSync(mkdtempSync(join(tmpdir(), "jg-sdk-ts-")));
  host = new Host(base);
  await host.start();
});

after(async () => {
  await host?.stop();
  if (base) rmSync(base, { recursive: true, force: true });
});

const rejectsKind = (p, kind) =>
  assert.rejects(p, (e) => {
    assert.ok(e instanceof JonggrangError, String(e));
    assert.equal(e.kind, kind, e.message);
    return true;
  });

async function pair(client, mode, addr) {
  const offer = await host.cmd(`pair ${mode}`, "offer");
  const [m, approved] = await Promise.all([client.pairLite(addr, host.hostId, offer.code, `ts-${mode}`), host.next("approved")]);
  assert.equal(approved.device, client.key.id);
  assert.equal(m.mode, mode);
  assert.equal(m.id, host.hostId);
  return m;
}

test("an unpaired device is refused with NotPaired", async () => {
  const c = new Client(DeviceKey.generate());
  const s = await c.connectLite(host.addr, host.hostId);
  await rejectsKind(s.operator(), "NotPaired");
});

test("a wrong pairing code is refused", async () => {
  const c = new Client(DeviceKey.generate());
  await host.cmd("pair read-only", "offer");
  await rejectsKind(c.pairLite(host.addr, host.hostId, "WRONG-CODE-0000", "ts-bad"), "PairRefused");
});

test("read-only over TCP: serverInfo, projects_list, events_wait, refusals, concurrency", async () => {
  const c = new Client(DeviceKey.generate(), { clientName: "sdk-ts-test" });
  const m = await pair(c, "read-only", host.addr);
  const s = await c.connect(m);
  assert.equal(s.transport, "lite");
  const op = await s.operator();
  try {
    assert.equal(op.info.serverInfo.name, "jonggrang-operator");
    assert.match(op.info.instructions ?? "", /read-only/);
    const names = (await op.tools()).map((t) => t.name);
    assert.ok(names.includes("projects_list"), names.join(","));
    assert.ok(!names.includes("task_add"), names.join(","));

    const projects = await op.projectsList();
    // The candi session's projects: none in the sandbox (no candi runs there).
    assert.ok(Array.isArray(projects.projects), JSON.stringify(projects));

    await rejectsKind(op.withProject(host.project).taskAdd({ id: "nope", title: "Not allowed" }), "ModeTooLow");

    const r = await op.eventsWait({ timeout: 1, kinds: ["task"], project: host.project });
    assert.equal(typeof r, "object");
    assert.ok(Array.isArray(r.events), JSON.stringify(r));

    const many = await Promise.all(Array.from({ length: 10 }, () => op.projectsList()));
    for (const p of many) assert.deepEqual(p, projects);
  } finally {
    op.close();
  }
});

test("full over ws://: task_add then team_status shows it; mode change and revoke close it", async () => {
  const c = new Client(DeviceKey.generate());
  const ws = `ws://${host.addr}/jonggrang-lite/1`;
  const m = await pair(c, "full", ws);
  assert.equal(m.ticket, ws);
  const s = await c.connect(m);
  const op = (await s.operator()).withProject(host.project);
  try {
    const added = await op.taskAdd({ id: "sdk-ts-demo", title: "From the TypeScript SDK" });
    assert.equal(typeof added, "string");
    const status = await op.teamStatus();
    assert.ok(JSON.stringify(status).includes("sdk-ts-demo"), JSON.stringify(status));

    // The events iterator ends on abort.
    const ac = new AbortController();
    const seen = [];
    const it = (async () => {
      for await (const ev of op.events({ timeout: 1, kinds: ["task"], signal: ac.signal })) seen.push(ev);
    })();
    setTimeout(() => ac.abort(), 1500);
    await it;

    await host.cmd(`mode ${c.key.id} read-only`, "ok");
    await rejectsKind(op.teamStatus({}, { timeoutMs: 10_000 }), "ModeChanged");
  } finally {
    op.close();
  }

  // Reconnect in the new mode: writes are refused now.
  const op2 = (await s.operator()).withProject(host.project);
  try {
    await rejectsKind(op2.taskAdd({ id: "sdk-ts-demo-2", title: "Refused" }), "ModeTooLow");
    await host.cmd(`revoke ${c.key.id}`, "ok");
    await rejectsKind(op2.teamStatus({}, { timeoutMs: 10_000 }), "Revoked");
  } finally {
    op2.close();
  }
  await rejectsKind(s.operator(), "NotPaired");
});
