/**
 * jonggrang-sdk: a TypeScript client for jonggrang hosts (browser, Node >= 20,
 * Bun, Deno). Pairing and the operator API over the lite transport (TCP or
 * WebSocket with Noise). Node's FileStore and the stdio operator
 * (`spawnOperator`) live in `jonggrang-sdk/node`.
 */
export { Client, Session, pairOn, SDK_VERSION, type ClientOptions, type PairOptions, type PairProgress } from "./client.js";
export { Operator, CONFIRM_PENDING, PaneStream, decodePaneOutput, EVENTS_CAPABILITY, PANE_CAPABILITY, EVENTS_NOTIFICATION, PANE_OUTPUT, type OpenOptions, type PaneStreamOptions, type PaneEvent, type PaneSnapshot, type PaneCursor, type Grant, type ConfirmPending, type EventsOptions, type OperatorEvent, type ToolInfo, type ToolResult, type InitializeResult } from "./operator.js";
export { JonggrangError, closeError, toolError, hostCodeOfDetail, HOST_CODES, type ErrorKind, type HostCode } from "./errors.js";
export { DeviceKey, Store, MemoryStore, LocalStorageStore, IndexedDbStore, type Machine } from "./store.js";
export { LiteTransport, type ClientTransport, type LiteOptions } from "./lite.js";
export { type ByteChannel, Inbox } from "./channel.js";
export { parseLiteAddr, dialTcp, dialWebSocket, defaultDialer, type LiteAddr, type Dialer, type WebSocketCtor } from "./dial.js";
export { parsePairUri, ticketHostId, PAIR_URI_PREFIX, PAIR_URI_VERSION, type PairUri } from "./pairuri.js";
export * as noise from "./noise.js";
export * from "./proto.js";
export * from "./tools.gen.js";
export type { JsonValue } from "./json.js";
