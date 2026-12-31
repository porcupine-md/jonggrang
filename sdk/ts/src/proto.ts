/**
 * Client protocol 1 constants. A test checks them against `protocol` in
 * docs/api/jonggrang-api.json.
 */
export const PROTOCOL_VERSION = 1;

/** The 4 bytes the opener writes first on every stream: `JGT\x01`. */
export const STREAM_HEADER = new Uint8Array([0x4a, 0x47, 0x54, 0x01]);

/** The stream kinds a client SDK speaks, by ALPN. */
export const ALPN = {
  pair: "jonggrang/pair/1",
  operator: "jonggrang/operator/1",
  term: "jonggrang/term/1",
  pane: "jonggrang/pane/1",
} as const;

export type StreamKind = keyof typeof ALPN;

/** Host close codes (`protocol.close_codes`). */
export const CLOSE = {
  done: 0,
  refused: 1,
  revoked: 2,
  mode_changed: 3,
  shutdown: 4,
} as const;

export const DEVICE_MODES = ["read-only", "control", "full"] as const;
export type Mode = (typeof DEVICE_MODES)[number];

export const LITE = {
  defaultPort: 7394,
  websocketPath: "/jonggrang-lite/1",
  noise: "Noise_IK_25519_ChaChaPoly_SHA256",
  prologue: "jonggrang-lite/1",
  helloVersion: 1,
  minRecord: 1024,
  maxRecord: 65535,
  handshakeTimeoutSecs: 30,
  kinds: [ALPN.operator, ALPN.pair, ALPN.pane, ALPN.term] as string[],
} as const;

/** MCP protocol versions the operator server speaks, newest first. */
export const MCP_VERSIONS = ["2025-06-18", "2025-03-26", "2024-11-05"] as const;

/** `serverInfo.name` of the operator server. */
export const OPERATOR_SERVER_NAME = "jonggrang-operator";

/** Longest operator JSON-RPC line. */
export const MAX_LINE_BYTES = 65536;
