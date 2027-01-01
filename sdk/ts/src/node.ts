/** Node, Bun and Deno extras: a file store and the operator over stdio. */
import { mkdir, readFile, writeFile, rename, chmod } from "node:fs/promises";
import { join } from "node:path";
import { homedir } from "node:os";
import { fromHex, hex } from "./bytes.js";
import { JonggrangError } from "./errors.js";
import { type Machine, Store } from "./store.js";

export { spawnOperator, operatorArgs, ChildChannel, type StdioOptions } from "./stdio.js";

/**
 * Keeps the key (`device.key`, hex, 0600) and the paired hosts
 * (`machines.json`, 0600) in one directory (0700): the layout of
 * jonggrang's tunnel dir and the Rust SDK's FileStore.
 */
export class FileStore extends Store {
  constructor(readonly dir: string) {
    super();
  }

  /** jonggrang's own tunnel dir (`$XDG_CONFIG_HOME/jonggrang/tunnel`): shares the device of `jonggrang tunnel join`. */
  static jonggrangDefault(): FileStore {
    const base = process.env.XDG_CONFIG_HOME || join(homedir(), ".config");
    return new FileStore(join(base, "jonggrang", "tunnel"));
  }

  private async write(name: string, text: string): Promise<void> {
    await mkdir(this.dir, { recursive: true, mode: 0o700 });
    const tmp = join(this.dir, `.${name}.${process.pid}.tmp`);
    await writeFile(tmp, text, { mode: 0o600 });
    await chmod(tmp, 0o600);
    await rename(tmp, join(this.dir, name));
  }

  private async read(name: string): Promise<string | null> {
    try {
      return await readFile(join(this.dir, name), "utf8");
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code === "ENOENT") return null;
      throw new JonggrangError("Io", `${join(this.dir, name)}: ${(e as Error).message}`, { cause: e });
    }
  }

  async loadKey(): Promise<Uint8Array | null> {
    const t = await this.read("device.key");
    if (t === null) return null;
    try {
      return fromHex(t);
    } catch {
      throw new JonggrangError("Invalid", `${join(this.dir, "device.key")}: not a hex key`);
    }
  }

  async saveKey(seed: Uint8Array): Promise<void> {
    await this.write("device.key", hex(seed) + "\n");
  }

  async loadMachines(): Promise<Machine[]> {
    const t = await this.read("machines.json");
    if (t === null) return [];
    try {
      const v = JSON.parse(t) as { machines?: Machine[] };
      return (v.machines ?? []).map((m) => ({ ...m, transport: m.transport ?? "iroh" }));
    } catch (e) {
      throw new JonggrangError("Invalid", `${join(this.dir, "machines.json")}: ${(e as Error).message}`, { cause: e });
    }
  }

  async saveMachines(machines: Machine[]): Promise<void> {
    await this.write("machines.json", JSON.stringify({ machines }, null, 2) + "\n");
  }
}
