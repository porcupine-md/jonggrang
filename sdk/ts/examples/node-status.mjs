#!/usr/bin/env node
// Pair once, then print a project's board.
//
//   On the host: jonggrang tunnel up --lite 0.0.0.0:7394
//                jonggrang tunnel pair --lite --mode read-only
//   Here:        node examples/node-status.mjs pair HOST:7394 <host-id> <code>
//                node examples/node-status.mjs status [project]
//
// The device key and paired hosts live in $JONGGRANG_DEVICE_DIR, default
// ~/.config/jonggrang-sdk-example (0600 files): outside any repo, because
// device.key is a private key.
import { homedir } from "node:os";
import { join } from "node:path";
import { Client } from "jonggrang-sdk";
import { FileStore } from "jonggrang-sdk/node";

const dir =
  process.env.JONGGRANG_DEVICE_DIR ??
  join(process.env.XDG_CONFIG_HOME || join(homedir(), ".config"), "jonggrang-sdk-example");
const store = new FileStore(dir);
const client = new Client(await store.loadOrCreateKey(), { clientName: "node-status example" });
const [cmd, ...args] = process.argv.slice(2);

if (cmd === "pair") {
  const [addr, hostId, code] = args;
  console.log("waiting for the host user to approve…");
  const machine = await client.pairLite(addr, hostId, code, "my-host");
  await store.saveMachine(machine);
  console.log(`paired with ${machine.name} (${machine.mode})`);
} else if (cmd === "status") {
  const machine = await store.machine("my-host");
  const session = await client.connect(machine);
  const op = await session.operator();
  try {
    const { projects } = await op.projectsList();
    console.log("projects:", projects.map((p) => p.name).join(", ") || "(none)");
    const project = args[0] ?? projects[0]?.path;
    if (project) console.log(JSON.stringify(await op.teamStatus({ project }), null, 2));
  } catch (e) {
    // e.kind: NotPaired, Revoked, ModeTooLow, ModeChanged (e.retryable), …
    console.error(`${e.kind ?? "error"}: ${e.message}`);
    process.exitCode = 1;
  } finally {
    op.close();
  }
} else {
  console.error("usage: node-status.mjs pair HOST:PORT HOST_ID CODE | status [project]");
  process.exitCode = 2;
}
