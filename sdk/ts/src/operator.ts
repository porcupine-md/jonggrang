import { type ByteChannel, Reader } from "./channel.js";
import { utf8, utf8d } from "./bytes.js";
import { JonggrangError, toolError } from "./errors.js";
import type { JsonValue } from "./json.js";
import { MAX_LINE_BYTES, MCP_VERSIONS, type Mode, STREAM_HEADER } from "./proto.js";
import { type CallOptions, TOOL_INFO, ToolMethods } from "./tools.gen.js";

/** `tools/list` entry. */
export interface ToolInfo {
  name: string;
  description?: string;
  inputSchema?: JsonValue;
}

/** A tool's raw result. */
export interface ToolResult {
  content: { type: string; text?: string }[];
  isError?: boolean;
  /**
   * The host's machine-readable extras: `code` on a refusal
   * (`confirm_denied`, `project_not_found`, ...), `confirm` after a
   * control-mode confirm. Absent from older hosts.
   */
  jonggrang?: { code?: string; confirm?: { id: string; outcome?: string }; [key: string]: JsonValue | undefined };
}

/** What the host granted this connection: the `jonggrang` block of `initialize`'s result. */
export interface Grant {
  /** `read-only`, `control` or `full`. */
  mode: Mode;
  /** The candi session in scope. */
  session?: string;
  /** Allowed project roots; empty: every project. */
  projects?: string[];
  /** Allowed candi sessions; empty: no limit. */
  sessions?: string[];
  /** Whether the raw `candi_call` tool is listed. */
  candi_call?: boolean;
  /** Seconds a control-mode confirm waits for the user. */
  confirm_timeout?: number;
  /** This device, as the host names it (`name (id prefix)`), over the tunnel. */
  device?: string | null;
}

/**
 * A call waiting for the host user's confirm (control mode): the
 * `notifications/jonggrang/confirm_pending` notification. The call returns
 * once the user answers: done, or a `Tool` error with code
 * `confirm_denied`, `confirm_timeout` or `confirm_nobody`. `id` is also the
 * id of the host's `host.confirm_pending` / `host.confirm_resolved` events.
 */
export interface ConfirmPending {
  id: string;
  /** The JSON-RPC id of the waiting `tools/call`. */
  request?: number;
  /** The tool waiting. */
  tool?: string;
  /** Why it needs a confirm. */
  why?: string;
  /** How long the host waits for the answer, in seconds. */
  secs?: number;
}

/** The notification an operator server sends when a call starts waiting for the host user's confirm. */
export const CONFIRM_PENDING = "notifications/jonggrang/confirm_pending";

/** `initialize`'s result. */
export interface InitializeResult {
  protocolVersion: string;
  serverInfo: { name: string; version?: string };
  instructions?: string;
  capabilities?: JsonValue;
  /** The granted mode and scope (absent from older hosts). */
  jonggrang?: Grant;
}

/** Options of the event stream. */
export interface EventsOptions {
  /** Start after this cursor (default: only new events). */
  cursor?: string;
  /** Kinds or prefixes, e.g. `["task", "review"]`. */
  kinds?: string[];
  /** Only this project's events (default: the operator's `withProject`). */
  project?: string;
  /** Only this pane's events: bare, or qualified `<session>/<pane>` (then that session's candi events). */
  pane?: string;
  /** Watch this candi session (in scope) instead of the operator's own; its events carry `session` and qualified pane ids. */
  session?: string;
  /** Long-poll length per call in seconds (default 30, at most 60). */
  timeout?: number;
  /** Ends the iteration. */
  signal?: AbortSignal;
  /** Called with each cursor, to persist it and resume after a reconnect. */
  onCursor?: (cursor: string) => void;
  /** Called when the host did not know the cursor and started over: refresh your state. */
  onReset?: () => void;
}

/** One event from `events_wait`: always has `kind`. */
export type OperatorEvent = { kind: string; [key: string]: JsonValue };

/** The JSON-RPC connection of one operator stream, shared by `withProject` views. */
class Rpc {
  private nextId = 1;
  private waiters = new Map<number, { resolve: (v: unknown) => void; reject: (e: unknown) => void }>();
  private failed: JonggrangError | null = null;
  private writing: Promise<void> = Promise.resolve();
  /** Callbacks for `CONFIRM_PENDING` notifications. */
  readonly confirmListeners = new Set<(c: ConfirmPending) => void>();

  constructor(private ch: ByteChannel) {
    void this.pump();
  }

  private async pump(): Promise<void> {
    const r = new Reader(this.ch);
    let err: JonggrangError;
    try {
      for (;;) {
        const line = await r.line(MAX_LINE_BYTES);
        if (line === null) break;
        if (line.length === 0) continue;
        let m: { id?: unknown; method?: unknown; params?: unknown; result?: unknown; error?: { code?: number; message?: string } };
        try {
          m = JSON.parse(utf8d.decode(line));
        } catch {
          continue;
        }
        if (typeof m !== "object" || m === null) continue;
        if (m.id === undefined && m.method === CONFIRM_PENDING) {
          const p = m.params as ConfirmPending | undefined;
          if (p && typeof p === "object" && typeof p.id === "string") {
            for (const f of this.confirmListeners) {
              try {
                f(p);
              } catch {
                // A listener's error is its own.
              }
            }
          }
          continue;
        }
        if (typeof m.id !== "number") continue;
        const w = this.waiters.get(m.id);
        if (!w) continue;
        this.waiters.delete(m.id);
        if (m.error) {
          w.reject(
            new JonggrangError("Rpc", `JSON-RPC error ${m.error.code}: ${m.error.message ?? ""}`, {
              rpcCode: m.error.code,
            }),
          );
        } else w.resolve(m.result);
      }
      err = new JonggrangError("Closed", "the operator stream ended");
    } catch (e) {
      err = e instanceof JonggrangError ? e : new JonggrangError("Io", String(e), { cause: e });
    }
    this.failed = err;
    for (const w of this.waiters.values()) w.reject(err);
    this.waiters.clear();
  }

  private send(msg: object): Promise<void> {
    const bytes = utf8.encode(JSON.stringify(msg) + "\n");
    const p = this.writing.then(() => this.ch.write(bytes));
    this.writing = p.catch(() => {});
    return p;
  }

  notify(method: string, params?: object): Promise<void> {
    return this.send(params ? { jsonrpc: "2.0", method, params } : { jsonrpc: "2.0", method });
  }

  request(method: string, params?: object, opts: CallOptions = {}): Promise<unknown> {
    if (this.failed) return Promise.reject(this.failed);
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      let timer: ReturnType<typeof setTimeout> | undefined;
      const done = () => {
        if (timer) clearTimeout(timer);
        opts.signal?.removeEventListener("abort", onAbort);
      };
      const onAbort = () => {
        this.waiters.delete(id);
        done();
        reject(new JonggrangError("Closed", `${method}: aborted`));
      };
      this.waiters.set(id, {
        resolve: (v) => (done(), resolve(v)),
        reject: (e) => (done(), reject(e)),
      });
      if (opts.timeoutMs !== undefined) {
        timer = setTimeout(() => {
          this.waiters.delete(id);
          done();
          reject(new JonggrangError("Unreachable", `${method}: no answer in ${opts.timeoutMs} ms`));
        }, opts.timeoutMs);
      }
      if (opts.signal) {
        if (opts.signal.aborted) return onAbort();
        opts.signal.addEventListener("abort", onAbort, { once: true });
      }
      const msg = params === undefined ? { jsonrpc: "2.0", id, method } : { jsonrpc: "2.0", id, method, params };
      this.send(msg).catch((e) => {
        this.waiters.delete(id);
        done();
        reject(e instanceof JonggrangError ? e : new JonggrangError("Closed", String(e), { cause: e }));
      });
    });
  }

  close(): void {
    this.ch.close();
  }
}

/**
 * The operator API of one stream: typed methods for every tool (generated
 * from the spec), `call` for any tool, `events` for the event stream.
 * Calls may run at the same time; replies are matched by id.
 */
export class Operator extends ToolMethods {
  /** `initialize`'s result: negotiated version, `serverInfo`, `instructions`. */
  readonly info: InitializeResult;

  private constructor(
    private rpc: Rpc,
    info: InitializeResult,
    /** The project filled in on project-scoped calls (`withProject`). */
    readonly project?: string,
  ) {
    super();
    this.info = info;
  }

  /** Opens the operator protocol on a stream (writes the header, runs `initialize`). */
  static async open(ch: ByteChannel, client: { name: string; version: string }): Promise<Operator> {
    await ch.write(STREAM_HEADER);
    const rpc = new Rpc(ch);
    let info: InitializeResult;
    try {
      info = (await rpc.request("initialize", {
        protocolVersion: MCP_VERSIONS[0],
        capabilities: {},
        clientInfo: client,
      })) as InitializeResult;
      if (!info || !(MCP_VERSIONS as readonly string[]).includes(info.protocolVersion)) {
        throw new JonggrangError("VersionMismatch", `the host speaks MCP ${info?.protocolVersion}, not one of ${MCP_VERSIONS.join(", ")}`);
      }
      await rpc.notify("notifications/initialized");
    } catch (e) {
      rpc.close();
      throw e;
    }
    return new Operator(rpc, info);
  }

  /** What the host granted: mode and scope (undefined from an older host that does not say). */
  get grant(): Grant | undefined {
    return this.info.jonggrang;
  }

  /**
   * The granted mode (undefined from an older host). After a `ModeChanged`
   * close, the error's `newMode` has the new one; reconnect to use it.
   */
  get mode(): Mode | undefined {
    return this.info.jonggrang?.mode;
  }

  /**
   * Calls `f` whenever a call on this stream starts waiting for the host
   * user's confirm (control mode). Returns a function that unsubscribes.
   */
  onConfirmPending(f: (c: ConfirmPending) => void): () => void {
    this.rpc.confirmListeners.add(f);
    return () => this.rpc.confirmListeners.delete(f);
  }

  /** A view that names `project` on every project-scoped call (same stream). */
  withProject(project: string): Operator {
    return new Operator(this.rpc, this.info, project);
  }

  /** Any JSON-RPC method. */
  request(method: string, params?: object, opts?: CallOptions): Promise<unknown> {
    return this.rpc.request(method, params, opts);
  }

  /** Keepalive. */
  async ping(opts?: CallOptions): Promise<void> {
    await this.rpc.request("ping", undefined, opts);
  }

  /** The tools this stream's mode lists. */
  async tools(opts?: CallOptions): Promise<ToolInfo[]> {
    const r = (await this.rpc.request("tools/list", {}, opts)) as { tools?: ToolInfo[] };
    return r?.tools ?? [];
  }

  /** `tools/call` without interpretation: the raw result, `isError` included. */
  async callRaw(name: string, args: Record<string, unknown> = {}, opts?: CallOptions): Promise<ToolResult> {
    const r = (await this.rpc.request("tools/call", { name, arguments: args }, opts)) as ToolResult;
    if (!r || !Array.isArray(r.content)) throw new JonggrangError("Protocol", `${name}: malformed tool result`);
    return r;
  }

  /**
   * Calls any tool: its text, parsed as JSON when the spec says the tool
   * answers JSON (or, for a tool the spec does not know, when it parses).
   * A tool error (`isError`) throws a `Tool` (or `ModeTooLow`) error.
   */
  async call(name: string, args: Record<string, unknown> = {}, opts?: CallOptions): Promise<JsonValue | string> {
    return this.callTool(name, args, opts);
  }

  override async callTool(name: string, args: Record<string, unknown>, opts?: CallOptions): Promise<JsonValue | string> {
    const info = TOOL_INFO[name];
    const a = { ...args };
    if (this.project !== undefined && a.project === undefined && (info ? info.project : false)) a.project = this.project;
    const r = await this.callRaw(name, a, opts);
    const text = r.content
      .filter((c) => c.type === "text")
      .map((c) => c.text ?? "")
      .join("");
    if (r.isError) throw toolError(name, text, typeof r.jonggrang?.code === "string" ? r.jonggrang.code : undefined);
    if (info && !info.json) return text;
    try {
      return JSON.parse(text) as JsonValue;
    } catch (e) {
      if (info?.json) throw new JonggrangError("Protocol", `${name}: result is not JSON: ${text.slice(0, 200)}`, { cause: e });
      return text;
    }
  }

  /**
   * The event stream: loops `events_wait`, yields each event and keeps the
   * cursor. Ends when `signal` aborts; throws when the stream fails (resume
   * from the last cursor on a new connection).
   */
  async *events(opts: EventsOptions = {}): AsyncGenerator<OperatorEvent, void, undefined> {
    let cursor = opts.cursor;
    const timeout = Math.min(Math.max(opts.timeout ?? 30, 1), 60);
    for (;;) {
      if (opts.signal?.aborted) return;
      const args: Record<string, unknown> = { timeout };
      if (cursor !== undefined) args.cursor = cursor;
      if (opts.kinds) args.kinds = opts.kinds;
      if (opts.project !== undefined) args.project = opts.project;
      if (opts.pane !== undefined) args.pane = opts.pane;
      if (opts.session !== undefined) args.session = opts.session;
      let r: { cursor?: string; events?: OperatorEvent[]; reset?: boolean };
      try {
        r = (await this.eventsWait(args, { timeoutMs: (timeout + 30) * 1000, signal: opts.signal })) as typeof r;
      } catch (e) {
        if (opts.signal?.aborted) return;
        throw e;
      }
      if (r.reset) opts.onReset?.();
      if (typeof r.cursor === "string") {
        cursor = r.cursor;
        opts.onCursor?.(cursor);
      }
      for (const ev of r.events ?? []) yield ev;
    }
  }

  /** Ends the stream (every view of it). */
  close(): void {
    this.rpc.close();
  }
}
