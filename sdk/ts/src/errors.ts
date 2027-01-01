import { DEVICE_MODES, type Mode } from "./proto.js";

/** What went wrong, mirroring the Rust SDK's `Error` variants. */
export type ErrorKind =
  | "NotPaired"
  | "Revoked"
  | "ModeTooLow"
  | "ModeChanged"
  | "HostStopped"
  | "PairRefused"
  | "Refused"
  | "VersionMismatch"
  | "Unreachable"
  | "Tool"
  | "Rpc"
  | "Protocol"
  | "Closed"
  | "Invalid"
  | "Io"
  | "Cancelled";

/**
 * Every failure of the SDK. Show `message` to the user: it carries the
 * host's reason. `kind` says what happened; `retryable` is true for exactly
 * `ModeChanged`, `Closed` and `Unreachable`, as in the Rust SDK.
 */
export class JonggrangError extends Error {
  readonly kind: ErrorKind;
  /** The close code (0-4) when the host closed or refused the connection. */
  readonly code?: number;
  /** The JSON-RPC error code, for `Rpc`. */
  readonly rpcCode?: number;
  /** The tool's name, for `Tool`. */
  readonly tool?: string;
  /**
   * For `Tool` (and `ModeTooLow` from a tool): the host's older, finer
   * code, its `jonggrang.code` (`confirm_denied`, `project_not_found`,
   * `bad_argument`, ...: docs/operator-mcp.md); undefined from a host that
   * sends none.
   */
  readonly toolCode?: string;
  /**
   * For `Tool`, `ModeTooLow` from a tool and `Rpc`: the host's stable
   * machine code (one of `HOST_CODES`), its `data.code`; for a tool error
   * from an older host its `toolCode` mapped onto the same set. Undefined
   * when the host sent neither. `errorCode` returns it.
   */
  readonly hostCode?: string;

  constructor(
    kind: ErrorKind,
    message: string,
    extra: { code?: number; rpcCode?: number; tool?: string; toolCode?: string; hostCode?: string; cause?: unknown } = {},
  ) {
    super(message, extra.cause === undefined ? undefined : { cause: extra.cause });
    this.name = "JonggrangError";
    this.kind = kind;
    this.code = extra.code;
    this.rpcCode = extra.rpcCode;
    this.tool = extra.tool;
    this.toolCode = extra.toolCode;
    this.hostCode = extra.hostCode ?? (extra.toolCode === undefined ? undefined : hostCodeOfDetail(extra.toolCode));
  }

  /**
   * A stable machine-readable code, as the Rust SDK's `Error::code()`:
   * `not_paired`, `revoked`, `mode` (mode too low), `mode_changed`,
   * `host_stopped`, `refused`, `pair_refused`, `version_mismatch`,
   * `unreachable`, `closed`, `protocol`, `invalid`, `io`, `rpc`,
   * `cancelled`; for `Tool` and `Rpc` the host's code (`hostCode`, one of
   * `HOST_CODES`; `failed` / `rpc` when it sent none). (`code` is the
   * numeric close code, `rpcCode` the JSON-RPC number.)
   */
  get errorCode(): string {
    if (this.kind === "Tool") return this.hostCode ?? "failed";
    if (this.kind === "Rpc") return this.hostCode ?? "rpc";
    return ERROR_CODES[this.kind];
  }

  /**
   * For `ModeChanged`: the device's new mode when the host named it
   * (`mode=<mode>` in the close reason); reconnect to use it.
   */
  get newMode(): Mode | undefined {
    if (this.kind !== "ModeChanged") return undefined;
    for (const w of this.message.split(/[;\s]+/)) {
      const m = w.trim();
      if (m.startsWith("mode=")) {
        const v = m.slice(5) as Mode;
        if (DEVICE_MODES.includes(v)) return v;
      }
    }
    return undefined;
  }

  /** True for `ModeChanged`, `Closed` and `Unreachable`: reconnect and retry. */
  get retryable(): boolean {
    return this.kind === "ModeChanged" || this.kind === "Closed" || this.kind === "Unreachable";
  }
}

/** Every machine code an operator host sends as `data.code` (the spec's `operator.error_codes`). */
export const HOST_CODES = [
  "not_found",
  "refused",
  "confirm_denied",
  "confirm_timeout",
  "confirm_nobody",
  "not_running",
  "unsupported",
  "mode",
  "invalid_args",
  "conflict",
  "busy",
  "internal",
] as const;

/** One of `HOST_CODES`. */
export type HostCode = (typeof HOST_CODES)[number];

/** An older host's finer `jonggrang.code` mapped onto `HOST_CODES`. */
export function hostCodeOfDetail(detail: string): string {
  switch (detail) {
    case "unknown_tool":
    case "project_not_found":
    case "no_board":
      return "not_found";
    case "out_of_scope":
      return "refused";
    case "project_ambiguous":
    case "bad_argument":
      return "invalid_args";
    case "rate_limited":
      return "busy";
    case "failed":
      return "internal";
    default:
      return detail;
  }
}

const ERROR_CODES: Record<ErrorKind, string> = {
  NotPaired: "not_paired",
  Revoked: "revoked",
  ModeTooLow: "mode",
  ModeChanged: "mode_changed",
  HostStopped: "host_stopped",
  PairRefused: "pair_refused",
  Refused: "refused",
  VersionMismatch: "version_mismatch",
  Unreachable: "unreachable",
  Tool: "failed",
  Rpc: "rpc",
  Protocol: "protocol",
  Closed: "closed",
  Invalid: "invalid",
  Io: "io",
  Cancelled: "cancelled",
};

/** Maps a host close code (refused in the handshake or closed later) to an error. */
export function closeError(code: number, reason: string): JonggrangError {
  const text = reason || "closed by the host";
  switch (code) {
    case 0:
      return new JonggrangError("Closed", `closed: ${text}`, { code });
    case 1:
      return classifyRefusal(text, code);
    case 2:
      return new JonggrangError("Revoked", `revoked: ${text}`, { code });
    case 3:
      return new JonggrangError("ModeChanged", `mode changed: ${text}`, { code });
    case 4:
      return new JonggrangError("HostStopped", `host stopped: ${text}`, { code });
    default:
      return new JonggrangError("Refused", `refused (${code}): ${text}`, { code });
  }
}

function classifyRefusal(reason: string, code: number): JonggrangError {
  const r = reason.toLowerCase();
  let kind: ErrorKind = "Refused";
  if (r.includes("not paired") || r.includes("pairing expired")) kind = "NotPaired";
  else if (
    r.includes("needs mode") ||
    r.includes("need mode") ||
    r.includes("read-only devices") ||
    r.includes("runs in read-only mode")
  )
    kind = "ModeTooLow";
  else if (r.includes("unknown stream kind")) kind = "VersionMismatch";
  return new JonggrangError(kind, `refused: ${reason}`, { code });
}

/**
 * The error for a tool that answered `isError: true`, with the host's codes
 * if it sent them: `toolCode` its `jonggrang.code`, `hostCode` its `data.code`.
 */
export function toolError(tool: string, message: string, toolCode?: string, hostCode?: string): JonggrangError {
  const extra = { tool, toolCode, hostCode };
  const mode = (hostCode ?? (toolCode === undefined ? undefined : hostCodeOfDetail(toolCode))) === "mode";
  if (mode || message.includes("runs in read-only mode")) {
    return new JonggrangError("ModeTooLow", message, extra);
  }
  return new JonggrangError("Tool", message, extra);
}
