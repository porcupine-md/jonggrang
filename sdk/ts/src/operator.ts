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
  /** On an error: its stable machine code (`HOST_CODES`). Absent from older hosts. */
  data?: { code?: string; [key: string]: JsonValue | undefined };
  /**
   * The host's machine-readable extras: `code` on a refusal, the older
   * finer code (`confirm_denied`, `project_not_found`, ...), `confirm`
   * after a control-mode confirm. Absent from older hosts.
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
  /** Callbacks for other notifications, by method. */
  private listeners = new Map<string, Set<(params: Record<string, unknown>) => void>>();
  /** Callbacks for the end of the stream. */
  private endListeners = new Set<(e: JonggrangError) => void>();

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
        let m: { id?: unknown; method?: unknown; params?: unknown; result?: unknown; error?: { code?: number; message?: string; data?: { code?: unknown } } };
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
        if (m.id === undefined && typeof m.method === "string") {
          const p = m.params;
          if (p && typeof p === "object" && !Array.isArray(p)) {
            for (const f of this.listeners.get(m.method) ?? []) {
              try {
                f(p as Record<string, unknown>);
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
              hostCode: typeof m.error.data?.code === "string" ? m.error.data.code : undefined,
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
    for (const f of this.endListeners) f(err);
    this.endListeners.clear();
  }

  /** Calls `f` with the params of every `method` notification. Returns a function that unsubscribes. */
  on(method: string, f: (params: Record<string, unknown>) => void): () => void {
    let set = this.listeners.get(method);
    if (!set) this.listeners.set(method, (set = new Set()));
    set.add(f);
    return () => set.delete(f);
  }

  /** Calls `f` once when the stream ends (at once if it has). Returns a function that unsubscribes. */
  onEnd(f: (e: JonggrangError) => void): () => void {
    if (this.failed) {
      f(this.failed);
      return () => {};
    }
    this.endListeners.add(f);
    return () => this.endListeners.delete(f);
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
      let sent = false;
      const onAbort = () => {
        this.waiters.delete(id);
        done();
        // Tell the server: a pending events_wait ends, the reply is dropped.
        if (sent && !this.failed) this.notify("notifications/cancelled", { requestId: id, reason: "aborted" }).catch(() => {});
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
          if (!this.failed) this.notify("notifications/cancelled", { requestId: id, reason: "timeout" }).catch(() => {});
          reject(new JonggrangError("Unreachable", `${method}: no answer in ${opts.timeoutMs} ms`));
        }, opts.timeoutMs);
      }
      if (opts.signal) {
        if (opts.signal.aborted) return onAbort();
        opts.signal.addEventListener("abort", onAbort, { once: true });
      }
      const msg = params === undefined ? { jsonrpc: "2.0", id, method } : { jsonrpc: "2.0", id, method, params };
      sent = true;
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

  /**
   * Opens the operator protocol on a stream: writes the header (unless
   * `opts.header` is false, as on stdio), runs `initialize`. `opts.push`
   * opts in to server push (`jonggrang/events`): `events()` then
   * subscribes instead of long-polling, when the host grants it.
   */
  static async open(ch: ByteChannel, client: { name: string; version: string }, opts: OpenOptions = {}): Promise<Operator> {
    const rpc = new Rpc(ch);
    let info: InitializeResult;
    try {
      if (opts.header !== false) await ch.write(STREAM_HEADER);
      info = (await rpc.request("initialize", {
        protocolVersion: MCP_VERSIONS[0],
        capabilities: opts.push ? { experimental: { [EVENTS_CAPABILITY]: {} } } : {},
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

  /** Whether the host pushes events (`events/subscribe`): asked for with `push` and granted. */
  get pushEvents(): boolean {
    return experimental(this.info, EVENTS_CAPABILITY)?.push === true;
  }

  /** Whether the host serves pane streams on this connection (`pane/subscribe`). */
  get paneStreams(): boolean {
    return experimental(this.info, PANE_CAPABILITY)?.stream === true;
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

  /**
   * A keepalive round trip: the JSON-RPC `ping` method, which every host
   * answers. `ping()` is the ping tool: the server's clock and version, to
   * measure latency.
   */
  async keepalive(opts?: CallOptions): Promise<void> {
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
    if (r.isError) {
      const str = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);
      throw toolError(name, text, str(r.jonggrang?.code), str(r.data?.code));
    }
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
    if (this.pushEvents) {
      yield* this.pushed(opts);
      return;
    }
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

  /** `events()` over server push: one `events/subscribe`, then its notifications. */
  private async *pushed(opts: EventsOptions): AsyncGenerator<OperatorEvent, void, undefined> {
    if (opts.signal?.aborted) return;
    const subscription = `sdk${++subscriptionSeq}`;
    const q = new Queue<{ cursor?: unknown; events?: unknown; reset?: unknown }>();
    const off = this.rpc.on(EVENTS_NOTIFICATION, (p) => {
      if (p.subscription === subscription) q.push(p);
    });
    const offEnd = this.rpc.onEnd((e) => q.end(e));
    const onAbort = () => q.end();
    opts.signal?.addEventListener("abort", onAbort, { once: true });
    let subscribed = false;
    try {
      const args: Record<string, unknown> = { subscription };
      if (opts.cursor !== undefined) args.cursor = opts.cursor;
      if (opts.kinds) args.kinds = opts.kinds;
      const project = opts.project ?? this.project;
      if (project !== undefined) args.project = project;
      if (opts.pane !== undefined) args.pane = opts.pane;
      if (opts.session !== undefined) args.session = opts.session;
      let r: { cursor?: unknown; reset?: unknown };
      try {
        r = (await this.rpc.request("events/subscribe", args, { signal: opts.signal })) as typeof r;
      } catch (e) {
        if (opts.signal?.aborted) return;
        throw e;
      }
      subscribed = true;
      if (r?.reset === true) opts.onReset?.();
      if (typeof r?.cursor === "string") opts.onCursor?.(r.cursor);
      for (;;) {
        const n = await q.next();
        if (n === null) return;
        if (n.reset === true) opts.onReset?.();
        if (typeof n.cursor === "string") opts.onCursor?.(n.cursor);
        if (Array.isArray(n.events)) for (const ev of n.events as OperatorEvent[]) yield ev;
      }
    } finally {
      off();
      offEnd();
      opts.signal?.removeEventListener("abort", onAbort);
      if (subscribed) this.rpc.request("events/unsubscribe", { subscription }, { timeoutMs: 5000 }).catch(() => {});
    }
  }

  /**
   * Watches one pane on this connection (`pane/subscribe`): a snapshot,
   * then its raw output, resizes and the end. For stdio connections,
   * which have no separate pane stream; the host must offer it
   * (`paneStreams`). `pane` is a `pane_list` id, bare or
   * `<session>/<pane>`. Viewing only: type with `paneSend` / `paneKeys`.
   */
  async paneStream(pane: string, opts: PaneStreamOptions = {}): Promise<PaneStream> {
    if (!this.paneStreams) throw new JonggrangError("Invalid", "this host does not serve pane streams on the operator connection (pane/subscribe)");
    const sub = new PaneSub(this.rpc);
    try {
      const args: Record<string, unknown> = { pane };
      if (opts.scrollbackLines !== undefined) args.scrollback_lines = opts.scrollbackLines;
      const r = (await this.rpc.request("pane/subscribe", args, { signal: opts.signal })) as { stream?: unknown; pane?: unknown };
      if (!r || typeof r.stream !== "string") throw new JonggrangError("Protocol", "pane/subscribe: no stream id in the reply");
      return sub.start(r.stream, typeof r.pane === "string" ? r.pane : pane, opts.signal);
    } catch (e) {
      sub.stop();
      throw e;
    }
  }

  /** Ends the stream (every view of it). */
  close(): void {
    this.rpc.close();
  }
}

/** Options of `Operator.open`. */
export interface OpenOptions {
  /** Write the stream header `JGT\x01` first (default true; false on stdio). */
  header?: boolean;
  /** Opt in to server push of events (`jonggrang/events`). */
  push?: boolean;
}

/** Options of `Operator.paneStream`. */
export interface PaneStreamOptions {
  /** History lines in the snapshot (host default 1000, at most 10000). */
  scrollbackLines?: number;
  /** Aborting it stops watching. */
  signal?: AbortSignal;
}

/** The pane's cursor in a snapshot. */
export interface PaneCursor {
  row: number;
  col: number;
  visible?: boolean;
}

/** The first event of a pane stream: the pane's size, cursor, scrollback and screen (ANSI rows). */
export interface PaneSnapshot {
  cols: number;
  rows: number;
  alternate_screen?: boolean;
  cursor?: PaneCursor | null;
  scrollback?: string;
  screen: string;
  title?: string | null;
  [key: string]: JsonValue | PaneCursor | null | undefined;
}

/**
 * What a pane stream delivers (the Rust SDK's `PaneEvent`): `snapshot`
 * first (render at its size), `data` (raw VT output from where the
 * snapshot ends), `resize`, and last `exit` (the pane is gone) or
 * `lagged` (this viewer fell behind: open a new stream). A host error
 * mid-stream is thrown as a `Refused` error.
 */
export type PaneEvent =
  | { kind: "snapshot"; snapshot: PaneSnapshot }
  | { kind: "data"; data: Uint8Array }
  | { kind: "resize"; cols: number; rows: number }
  | { kind: "exit" }
  | { kind: "lagged" };

/** The capability keys and the push notification of the operator server. */
export const EVENTS_CAPABILITY = "jonggrang/events";
export const PANE_CAPABILITY = "jonggrang/pane";
export const EVENTS_NOTIFICATION = "notifications/jonggrang/events";
export const PANE_OUTPUT = "pane/output";

let subscriptionSeq = 0;

function experimental(info: InitializeResult, key: string): Record<string, unknown> | undefined {
  const caps = info.capabilities as { experimental?: Record<string, unknown> } | null | undefined;
  const v = caps && typeof caps === "object" ? caps.experimental?.[key] : undefined;
  return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : undefined;
}

/** A push queue read by an async loop; `end(error)` finishes it. */
class Queue<T> {
  private items: T[] = [];
  private waiter: ((v: void) => void) | null = null;
  private ended = false;
  private error: unknown = undefined;

  push(v: T): void {
    if (this.ended) return;
    this.items.push(v);
    this.wake();
  }

  end(error?: unknown): void {
    if (this.ended) return;
    this.ended = true;
    this.error = error;
    this.wake();
  }

  get done(): boolean {
    return this.ended && this.items.length === 0;
  }

  private wake(): void {
    const w = this.waiter;
    this.waiter = null;
    w?.();
  }

  /** The next item; `null` at the end; throws the end's error. */
  async next(): Promise<T | null> {
    for (;;) {
      const v = this.items.shift();
      if (v !== undefined) return v;
      if (this.ended) {
        if (this.error !== undefined) throw this.error;
        return null;
      }
      await new Promise<void>((r) => (this.waiter = r));
    }
  }
}

function fromB64(s: string): Uint8Array {
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** One `pane/output` notification as an event; `undefined` for kinds this SDK does not know. */
export function decodePaneOutput(p: Record<string, unknown>): PaneEvent | JonggrangError | undefined {
  switch (p.kind) {
    case "snapshot": {
      const snap = p.snapshot as PaneSnapshot | undefined;
      if (!snap || typeof snap !== "object" || typeof snap.cols !== "number" || typeof snap.rows !== "number") {
        return new JonggrangError("Protocol", "pane snapshot: malformed");
      }
      return { kind: "snapshot", snapshot: snap };
    }
    case "data":
      if (typeof p.b64 !== "string") return new JonggrangError("Protocol", "pane data: no b64");
      try {
        return { kind: "data", data: fromB64(p.b64) };
      } catch (e) {
        return new JonggrangError("Protocol", "pane data: bad base64", { cause: e });
      }
    case "resize":
      if (typeof p.cols !== "number" || typeof p.rows !== "number") return new JonggrangError("Protocol", "bad resize");
      return { kind: "resize", cols: p.cols, rows: p.rows };
    case "exit":
      return { kind: "exit" };
    case "lagged":
      return { kind: "lagged" };
    case "error":
      return new JonggrangError("Refused", typeof p.message === "string" ? p.message : "pane stream error");
    default:
      return undefined;
  }
}

/** The listener side of one `pane/subscribe`: buffers output that arrives before the reply names the stream. */
class PaneSub {
  private early: Record<string, unknown>[] = [];
  private id: string | null = null;
  private q = new Queue<PaneEvent>();
  private offs: (() => void)[] = [];

  constructor(private rpc: Rpc) {
    this.offs.push(
      rpc.on(PANE_OUTPUT, (p) => {
        if (this.id === null) {
          if (this.early.length < 1024) this.early.push(p);
        } else if (p.stream === this.id) this.feed(p);
      }),
      rpc.onEnd((e) => this.q.end(e)),
    );
  }

  private feed(p: Record<string, unknown>): void {
    const ev = decodePaneOutput(p);
    if (ev === undefined) return;
    if (ev instanceof JonggrangError) {
      this.q.end(ev);
      this.stop();
      return;
    }
    this.q.push(ev);
    if (ev.kind === "exit" || ev.kind === "lagged") {
      this.q.end();
      this.stop();
    }
  }

  start(id: string, pane: string, signal?: AbortSignal): PaneStream {
    this.id = id;
    for (const p of this.early.splice(0)) if (p.stream === id) this.feed(p);
    return new PaneStream(id, pane, this.q, this, this.rpc, signal);
  }

  stop(): void {
    for (const off of this.offs.splice(0)) off();
  }

  get ended(): boolean {
    return this.offs.length === 0;
  }
}

/**
 * A pane being watched over the operator connection: `for await` its
 * events, or `next()`. `close()` (or the signal) stops watching with
 * `pane/unsubscribe`; the pane keeps running.
 */
export class PaneStream implements AsyncIterable<PaneEvent> {
  private closed = false;

  /** @internal */
  constructor(
    /** The host's stream id. */
    readonly stream: string,
    /** The pane watched, as the host names it. */
    readonly pane: string,
    private q: Queue<PaneEvent>,
    private sub: PaneSub,
    private rpc: Rpc,
    private signal?: AbortSignal,
  ) {
    if (signal) {
      if (signal.aborted) this.close();
      else signal.addEventListener("abort", () => this.close(), { once: true });
    }
  }

  /** The next event; `null` after the last one. Throws a host error or a closed connection. */
  next(): Promise<PaneEvent | null> {
    return this.q.next();
  }

  async *[Symbol.asyncIterator](): AsyncIterator<PaneEvent> {
    try {
      for (;;) {
        const ev = await this.q.next();
        if (ev === null) return;
        yield ev;
      }
    } finally {
      this.close();
    }
  }

  /** Stops watching (idempotent). */
  close(): void {
    if (this.closed) return;
    this.closed = true;
    const live = !this.sub.ended;
    this.sub.stop();
    this.q.end();
    if (live) this.rpc.request("pane/unsubscribe", { stream: this.stream }, { timeoutMs: 5000 }).catch(() => {});
  }
}
