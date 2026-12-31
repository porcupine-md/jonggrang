"""Client protocol 1 constants (``protocol`` in docs/api/jonggrang-api.json;
tests/test_spec.py checks them against the spec)."""

STREAM_HEADER = b"JGT\x01"
ALPN_PAIR = b"jonggrang/pair/1"
ALPN_OPERATOR = b"jonggrang/operator/1"
ALPN_TERM = b"jonggrang/term/1"
ALPN_PANE = b"jonggrang/pane/1"
LITE_PORT = 7394
LITE_WS_PATH = "/jonggrang-lite/1"
LITE_KINDS = (ALPN_OPERATOR, ALPN_PAIR, ALPN_PANE, ALPN_TERM)
MAX_LINE_BYTES = 65536
DEVICE_MODES = ("read-only", "control", "full")
MCP_PROTOCOL_VERSIONS = ("2025-06-18", "2025-03-26", "2024-11-05")
SERVER_NAME = "jonggrang-operator"
CLOSE_CODES = {"done": 0, "refused": 1, "revoked": 2, "mode_changed": 3, "shutdown": 4}
