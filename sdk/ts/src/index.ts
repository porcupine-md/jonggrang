/**
 * jonggrang-sdk: a TypeScript client for jonggrang hosts (browser, Node >= 20,
 * Bun, Deno). Pairing and the operator API over the lite transport (TCP or
 * WebSocket with Noise). Node's FileStore lives in `jonggrang-sdk/node`.
 */
export { Client, Session, pairOn, SDK_VERSION, type ClientOptions } from "./client.js";
export { Operator, type EventsOptions, type OperatorEvent, type ToolInfo, type ToolResult, type InitializeResult } from "./operator.js";
export { JonggrangError, closeError, toolError, type ErrorKind } from "./errors.js";
export { DeviceKey, Store, MemoryStore, LocalStorageStore, IndexedDbStore, type Machine } from "./store.js";
export { LiteTransport, type ClientTransport, type LiteOptions } from "./lite.js";
export { type ByteChannel, Inbox } from "./channel.js";
export { parseLiteAddr, dialTcp, dialWebSocket, defaultDialer, type LiteAddr, type Dialer, type WebSocketCtor } from "./dial.js";
export { parsePairUri, PAIR_URI_PREFIX, PAIR_URI_VERSION, type PairUri } from "./pairuri.js";
export * as noise from "./noise.js";
export * from "./proto.js";
export * from "./tools.gen.js";
export type { JsonValue } from "./json.js";
