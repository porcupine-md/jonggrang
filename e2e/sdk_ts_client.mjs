#!/usr/bin/env node
// The TypeScript SDK (sdk/ts, built into sdk/ts/dist) driven by the `sdk`
// e2e scenario (e2e/38-sdk.yaml) over lite. The device key and the paired
// host live in $SDK_DIR (the sandbox's), never in a real config dir.
//
//   sdk_ts_client.mjs pair ADDR HOST_ID CODE NAME
//   sdk_ts_client.mjs status NAME PROJECT        team_status as JSON
//   sdk_ts_client.mjs add NAME PROJECT ID         task_add
//   sdk_ts_client.mjs watch NAME PROJECT MATCH    events until one contains MATCH
//
// Errors print `error <kind>: <message>` and exit 1.
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const dist = join(here, "..", "sdk", "ts", "dist");
const { Client } = await import(join(dist, "index.js"));
const { FileStore } = await import(join(dist, "node.js"));

const dir = process.env.SDK_DIR;
if (!dir) {
  console.error("SDK_DIR is not set");
  process.exit(2);
}
const store = new FileStore(dir);
const client = new Client(await store.loadOrCreateKey(), { clientName: "e2e ts" });
const [cmd, ...args] = process.argv.slice(2);

async function operator(name, project) {
  const session = await client.connect(await store.machine(name));
  return (await session.operator()).withProject(project);
}

try {
  if (cmd === "pair") {
    const [addr, hostId, code, name] = args;
    const m = await client.pairLite(addr, hostId, code, name);
    await store.saveMachine(m);
    console.log(`paired as ${m.mode} with ${m.id} over ${m.ticket}`);
  } else if (cmd === "status") {
    const op = await operator(args[0], args[1]);
    console.log(JSON.stringify(await op.teamStatus(), null, 2));
    op.close();
  } else if (cmd === "add") {
    const op = await operator(args[0], args[1]);
    console.log(await op.taskAdd({ id: args[2], title: "added from TypeScript", role: "lead", accept: "true" }));
    op.close();
  } else if (cmd === "watch") {
    const op = await operator(args[0], args[1]);
    console.log("watching");
    for await (const ev of op.events({ kinds: ["task"], timeout: 10 })) {
      const line = JSON.stringify(ev);
      console.log(`event ${line}`);
      if (line.includes(args[2])) break;
    }
    op.close();
  } else {
    console.error("usage: sdk_ts_client.mjs pair|status|add|watch …");
    process.exit(2);
  }
} catch (e) {
  console.error(`error ${e.kind ?? "unknown"}: ${e.message}`);
  process.exit(1);
}
process.exit(0);
