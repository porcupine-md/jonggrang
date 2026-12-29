/** Any JSON value, as a tool's parsed result. */
export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };
