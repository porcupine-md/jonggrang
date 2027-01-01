/**
 * Node only: the operator API over stdio. Spawns `jonggrang mcp --operator …`
 * as a child process and speaks JSON-RPC lines on its stdin/stdout: no
 * pairing, no tunnel. Events are pushed (`events/subscribe`) and panes are
 * watched over the same pipe (`pane/subscribe`).
 */
import { spawn as nodeSpawn, type ChildProcess, type SpawnOptions } from "node:child_process";
import { type ByteChannel, Inbox } from "./channel.js";
import { SDK_VERSION } from "./client.js";
import { JonggrangError } from "./errors.js";
import { Operator } from "./operator.js";
import type { Mode } from "./proto.js";

/** Options of `spawnOperator`. */
export interface StdioOptions {
  /** The program (default `jonggrang`, found on PATH). */
  command?: string;
  /**
   * The full argument list, replacing the one built from `mode`, `session`,
   * `projects`, `allowSessions`, `root` (default
   * `["mcp", "--operator", …]`). Use it for a wrapper such as `ssh host
   * jonggrang mcp --operator`.
   */
  args?: string[];
  /** `--mode`: `read-only`, `control` (the server's default) or `full`. */
  mode?: Mode;
  /** `--session`: the candi session in scope. */
  session?: string;
  /** `--project`, repeated: the allowed project roots. */
  projects?: string[];
  /** `--allow-session`, repeated: the allowed candi sessions. */
  allowSessions?: string[];
  /** `--root`: the project root. */
  root?: string;
  /** The child's working directory. */
  cwd?: string;
  /** The child's environment (default: this process's). */
  env?: NodeJS.ProcessEnv;
  /** `clientInfo.name` in `initialize` (default `jonggrang-sdk-ts`). */
  clientName?: string;
  /** Opt in to server push of events (default true): `events()` subscribes instead of long-polling. */
  push?: boolean;
  /** How long `close()` waits for the child to exit after closing its stdin before it kills it, in ms (default 2000). */
  killAfterMs?: number;
  /** Spawns the child (default node:child_process `spawn`; for tests and custom sandboxes). */
  spawn?: (command: string, args: string[], opts: SpawnOptions) => ChildProcess;
}

/** The argument list `spawnOperator` runs when `opts.args` is absent. */
export function operatorArgs(opts: StdioOptions = {}): string[] {
  if (opts.args) return [...opts.args];
  const a = ["mcp", "--operator"];
  if (opts.mode) a.push("--mode", opts.mode);
  if (opts.session) a.push("--session", opts.session);
  for (const p of opts.projects ?? []) a.push("--project", p);
  for (const s of opts.allowSessions ?? []) a.push("--allow-session", s);
  if (opts.root) a.push("--root", opts.root);
  return a;
}

/**
 * A child process's stdin/stdout as a ByteChannel. It ends when the child
 * has exited and its pipes closed; a failing child ends it with a `Closed`
 * error that carries the exit status and the tail of its stderr.
 */
export class ChildChannel implements ByteChannel {
  private inbox = new Inbox();
  private stderrTail = "";
  private exited = false;
  private closing = false;
  private killTimer: ReturnType<typeof setTimeout> | undefined;
  private endError: JonggrangError | null = null;
  private endWaiters: (() => void)[] = [];

  constructor(
    /** The child process. */
    readonly child: ChildProcess,
    private killAfterMs = 2000,
  ) {
    child.stdout?.on("data", (b: Buffer) => this.inbox.push(new Uint8Array(b.buffer, b.byteOffset, b.byteLength)));
    child.stderr?.on("data", (b: Buffer) => {
      this.stderrTail = (this.stderrTail + b.toString("utf8")).slice(-2000);
    });
    child.stdin?.on("error", () => {
      // EPIPE after the child exited: the close below reports it.
    });
    child.on("error", (e) => {
      this.exited = true;
      const msg = (e as NodeJS.ErrnoException).code === "ENOENT" ? `${child.spawnfile}: not found (is jonggrang on PATH?)` : String(e);
      this.finish(new JonggrangError("Unreachable", msg, { cause: e }));
    });
    child.on("close", (code, signal) => {
      this.exited = true;
      if (this.killTimer) clearTimeout(this.killTimer);
      if (this.closing || code === 0) this.finish(null);
      else {
        const how = code !== null ? `exit status ${code}` : `signal ${signal}`;
        const tail = this.stderrTail.trim();
        this.finish(new JonggrangError("Closed", `${child.spawnfile} ended (${how})${tail ? `: ${tail}` : ""}`));
      }
    });
  }

  private finish(e: JonggrangError | null): void {
    if (e && !this.endError) this.endError = e;
    if (e) this.inbox.end(e);
    else this.inbox.end();
    for (const w of this.endWaiters.splice(0)) w();
  }

  /** After a failed write: the child's own failure (exit status, stderr) when it ends soon, else `e`. */
  private async writeFailed(e: Error): Promise<never> {
    if (!this.exited) {
      await new Promise<void>((r) => {
        const t = setTimeout(r, 500);
        this.endWaiters.push(() => (clearTimeout(t), r()));
      });
    }
    throw this.endError ?? new JonggrangError("Closed", `write to the operator process: ${e.message}`, { cause: e });
  }

  write(bytes: Uint8Array): Promise<void> {
    const w = this.child.stdin;
    if (!w || w.destroyed || this.exited || this.closing) return Promise.reject(new JonggrangError("Closed", "the operator process has ended"));
    return new Promise((resolve, reject) => {
      w.write(bytes, (e) => (e ? this.writeFailed(e).catch(reject) : resolve()));
    });
  }

  read(): Promise<Uint8Array | null> {
    return this.inbox.read();
  }

  /** Closes the child's stdin (the server then exits) and kills it if it is still running after `killAfterMs`. */
  close(): void {
    if (this.closing) return;
    this.closing = true;
    this.child.stdin?.end();
    if (this.exited) return;
    this.killTimer = setTimeout(() => {
      if (!this.exited) this.child.kill("SIGKILL");
    }, this.killAfterMs);
    this.killTimer.unref?.();
  }
}

/**
 * The operator API of a local (or wrapped) `jonggrang mcp --operator`:
 * spawns it, runs `initialize` (without the tunnel's stream header) and
 * returns the Operator. `close()` ends it: stdin closes, pending calls
 * fail with `Closed`, and the child is killed if it does not exit.
 *
 * ```ts
 * const op = await spawnOperator({ mode: "read-only" });
 * for await (const ev of op.events({ kinds: ["task"] })) console.log(ev);
 * ```
 */
export async function spawnOperator(opts: StdioOptions = {}): Promise<Operator> {
  const command = opts.command ?? "jonggrang";
  const child = (opts.spawn ?? nodeSpawn)(command, operatorArgs(opts), {
    cwd: opts.cwd,
    env: opts.env,
    stdio: ["pipe", "pipe", "pipe"],
  });
  const ch = new ChildChannel(child, opts.killAfterMs);
  return Operator.open(ch, { name: opts.clientName ?? "jonggrang-sdk-ts", version: SDK_VERSION }, { header: false, push: opts.push ?? true });
}
