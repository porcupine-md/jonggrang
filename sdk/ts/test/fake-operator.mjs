// A fake `jonggrang mcp --operator` for the stdio tests: JSON-RPC lines on
// stdin/stdout, push events, pane/output streams, cancel, out-of-order
// replies. Arguments: `--log FILE` gets one JSON line per message received
// (plus {"pid"} first and {"args"}); `--stubborn` keeps running after stdin
// closes (the client must kill it); `--fail` exits 3 with a message on
// stderr before answering. Other arguments are ignored.
import { appendFileSync } from "node:fs";
import { createInterface } from "node:readline";

const argv = process.argv.slice(2);
const logFile = argv.includes("--log") ? argv[argv.indexOf("--log") + 1] : null;
const log = (o) => logFile && appendFileSync(logFile, JSON.stringify(o) + "\n");
log({ pid: process.pid });
log({ args: argv });
if (argv.includes("--fail")) {
  process.stderr.write("jonggrang: no such project\n");
  process.exit(3);
}

const out = (o) => process.stdout.write(JSON.stringify(o) + "\n");
const reply = (id, result) => out({ jsonrpc: "2.0", id, result });
const text = (id, t) => reply(id, { content: [{ type: "text", text: t }], isError: false });
let push = false;
const waits = new Map();

const rl = createInterface({ input: process.stdin });
rl.on("line", (line) => {
  const m = JSON.parse(line);
  log(m);
  const p = m.params ?? {};
  switch (m.method) {
    case "initialize":
      push = !!p.capabilities?.experimental?.["jonggrang/events"];
      return reply(m.id, {
        protocolVersion: p.protocolVersion,
        serverInfo: { name: "jonggrang-operator", version: "0.0.0" },
        capabilities: { tools: {}, experimental: { "jonggrang/pane": { stream: true }, ...(push ? { "jonggrang/events": { push: true } } : {}) } },
        jonggrang: { mode: "read-only" },
      });
    case "notifications/cancelled": {
      const id = waits.get(p.requestId);
      if (id !== undefined) waits.delete(p.requestId);
      return;
    }
    case "tools/call":
      if (p.name === "slow") return setTimeout(() => text(m.id, '"slow"'), 200);
      if (p.name === "team_status") return text(m.id, '{"ok":true}');
      if (p.name === "events_wait") return waits.set(m.id, m.id); // answered never: cancelled
      return text(m.id, "?");
    case "events/subscribe":
      if (!push) return out({ jsonrpc: "2.0", id: m.id, error: { code: -32601, message: "no push" } });
      reply(m.id, { subscription: p.subscription ?? "s1", cursor: "c1", reset: p.cursor === "old" });
      setTimeout(() => {
        // Another subscription's events first: must not show up.
        out({ jsonrpc: "2.0", method: "notifications/jonggrang/events", params: { subscription: "other", cursor: "x", events: [{ kind: "nope" }] } });
        out({ jsonrpc: "2.0", method: "notifications/jonggrang/events", params: { subscription: p.subscription, cursor: "c2", events: [{ kind: "task.added", task: "a" }, { kind: "task.done", task: "a" }] } });
        out({ jsonrpc: "2.0", method: "notifications/jonggrang/events", params: { subscription: p.subscription, cursor: "c3", events: [{ kind: "review.approved", task: "a" }] } });
      }, 20);
      return;
    case "events/unsubscribe":
      return reply(m.id, {});
    case "pane/subscribe": {
      if (p.pane === "nope") return out({ jsonrpc: "2.0", id: m.id, error: { code: -32602, message: "no such pane" } });
      const stream = `p${m.id}`;
      const po = (o) => out({ jsonrpc: "2.0", method: "pane/output", params: { stream, pane: p.pane, ...o } });
      // The first frame before the reply: the client must keep it.
      po({ kind: "snapshot", snapshot: { cols: 80, rows: 24, alternate_screen: false, scrollback: "", screen: "$ ", scrollback_lines: p.scrollback_lines ?? null } });
      reply(m.id, { stream, pane: p.pane });
      po({ kind: "data", b64: Buffer.from("hi\r\n").toString("base64") });
      po({ kind: "future-kind" });
      po({ kind: "resize", cols: 100, rows: 30 });
      if (p.pane === "w1:err") po({ kind: "error", message: "candi went away" });
      else if (p.pane === "w1:lag") po({ kind: "lagged" });
      else if (p.pane !== "w1:live") po({ kind: "exit", code: 0 });
      return;
    }
    case "pane/unsubscribe":
      return reply(m.id, {});
    case "ping":
      return reply(m.id, {});
    default:
      if (m.id !== undefined) out({ jsonrpc: "2.0", id: m.id, error: { code: -32601, message: "unknown" } });
  }
});
rl.on("close", () => {
  log({ eof: true });
  if (argv.includes("--stubborn")) setInterval(() => {}, 1000);
  else process.exit(0);
});
