/* jonggrang C SDK (MIT): a jonggrang client for embedded devices (ESP32
 * with ESP-IDF or Arduino) and POSIX, over the lite transport.
 *
 * Portable C99. No malloc: you hand the client its buffers. The socket is
 * yours too, behind four callbacks (jg_transport), so the same code runs on
 * ESP-IDF/lwIP sockets, an Arduino WiFiClient or POSIX sockets.
 *
 *   jg_client c;
 *   jg_client_init(&c, &io, rng, NULL, seed, host_id, rx, sizeof rx,
 *                  tx, sizeof tx, line, sizeof line);
 *   jg_pair(&c, "192.168.1.10", 7394, "ABCD-EFGH", "esp32", mode, sizeof mode, NULL);
 *   jg_operator_open(&c, "192.168.1.10", 7394, "my-device");
 *   jg_team_status(&c, NULL, &text, &len);
 *   jg_close(&c);
 *
 * Protocol: docs/protocol.md in the jonggrang repository. Guide and
 * footprint: docs/sdk.md ("C SDK") and sdk/c/README.md. */
#ifndef JONGGRANG_H
#define JONGGRANG_H

#include <stddef.h>
#include <stdint.h>

#include "jg_json.h"
#include "jg_lite.h"

#ifdef __cplusplus
extern "C" {
#endif

#define JG_SDK_VERSION "0.53.1"
#define JG_LITE_PORT 7394
#define JG_ALPN_OPERATOR "jonggrang/operator/1"
#define JG_ALPN_PAIR "jonggrang/pair/1"

/* Close codes (docs/protocol.md, Errors). */
#define JG_CLOSE_DONE 0
#define JG_CLOSE_REFUSED 1
#define JG_CLOSE_REVOKED 2
#define JG_CLOSE_MODE_CHANGED 3
#define JG_CLOSE_SHUTDOWN 4

/* Your socket. Every callback gets ctx. */
typedef struct {
    void *ctx;
    /* Connect a TCP socket to host:port (an IP address or a name). 0 = ok. */
    int (*connect)(void *ctx, const char *host, uint16_t port);
    /* Send up to len bytes: the number sent (> 0), or < 0 on error. */
    int (*send)(void *ctx, const uint8_t *data, size_t len);
    /* Wait up to timeout_ms for bytes: the number read (> 0), 0 on timeout,
     * < 0 when the connection closed or failed. */
    int (*recv)(void *ctx, uint8_t *buf, size_t cap, uint32_t timeout_ms);
    /* Close the socket (also called after a failed connect). */
    void (*close)(void *ctx);
} jg_transport;

/* Fill buf with len bytes from a real random source (esp_fill_random,
 * getrandom). 0 = ok. Used for the handshake's ephemeral key. */
typedef int (*jg_random_fn)(void *ctx, uint8_t *buf, size_t len);

typedef struct {
    /* setup (jg_client_init) */
    const jg_transport *io;
    jg_random_fn random;
    void *random_ctx;
    uint8_t seed[32];      /* the device's ed25519 seed: keep it secret */
    uint8_t device_id[32]; /* its public key: the device id */
    uint8_t host_id[32];   /* the host's ed25519 public key */
    uint8_t *rx;           /* receive buffer: the largest record + 2 */
    size_t rx_cap;
    uint8_t *tx;           /* send buffer: one record + 2 */
    size_t tx_cap;
    char *line;            /* one JSON line, sent or received */
    size_t line_cap;
    uint32_t timeout_ms;   /* per receive (default 15000) */
    uint32_t pair_timeout_ms; /* waiting for the host user's approval (default 120000) */
    /* connection state */
    int open;
    jg_lite_transport t;
    size_t rx_have;  /* raw bytes in rx */
    size_t rec_len;  /* the record whose plaintext is being read (with its prefix) */
    size_t pt_off;   /* unread plaintext in rx */
    size_t pt_len;
    size_t line_len; /* bytes of a partial received line */
    int line_skip;   /* discarding a line that did not fit */
    long long next_id;
    long long call_id; /* the tools/call in flight (jg_call_begin) */
    /* why the host refused or closed (JG_EREFUSED / JG_ECLOSED) */
    uint32_t close_code;
    char close_reason[128];
    /* after jg_call's JG_ETOOL or JG_ERPC: the host's machine code, its
     * data.code (not_found, refused, confirm_denied, invalid_args,
     * conflict, busy, internal ...: docs/operator-mcp.md "Error codes");
     * "" when the host sent none (an older host). */
    char error_code[24];
} jg_client;

/* Sets up c (no I/O). rx_cap: at least 1026 (records of 1 KiB; the device
 * announces rx_cap - 2, at most 65535). tx_cap: at least 256. line_cap:
 * the largest JSON-RPC answer you accept (4 KiB is plenty for a board
 * summary of a small team). */
int jg_client_init(jg_client *c, const jg_transport *io, jg_random_fn random, void *random_ctx,
                   const uint8_t seed[32], const uint8_t host_id[32], uint8_t *rx,
                   size_t rx_cap, uint8_t *tx, size_t tx_cap, char *line, size_t line_cap);

/* --- the stream --- */

/* Connects, runs the handshake for alpn and writes the stream header.
 * JG_EREFUSED: c->close_code / c->close_reason say why. */
int jg_open(jg_client *c, const char *host, uint16_t port, const char *alpn);
/* Writes stream bytes (split into records). */
int jg_write(jg_client *c, const void *data, size_t len);
/* Reads stream bytes: the number read (> 0) or an error. */
int jg_read(jg_client *c, uint8_t *buf, size_t cap);
/* Reads one line into c->line (NUL-terminated, without the newline).
 * JG_ETOOBIG: the line did not fit and was skipped. */
int jg_read_line(jg_client *c, const char **line, size_t *len);
/* Sends a close record (code 0) and closes the socket. Safe to repeat. */
void jg_close(jg_client *c);

/* --- pairing --- */

/* Pairs this device with the one-time code from `jonggrang tunnel pair
 * --lite`; waits for the host user to approve. mode gets the granted mode
 * ("read-only", "control" or "full"), expires the expiry (unix seconds, 0:
 * never); both may be NULL. JG_EREFUSED: c->close_reason has the host's
 * error. */
int jg_pair(jg_client *c, const char *host, uint16_t port, const char *code, const char *name,
            char *mode, size_t mode_cap, uint64_t *expires);

/* --- pairing URI --- */

/* The jonggrang://pair?... URI of the QR code `jonggrang tunnel pair
 * --lite` shows (docs/protocol.md, "Pairing URI"). */
#define JG_PAIR_URI_MAX_ADDRS 4 /* TCP addresses kept; more are ignored */

typedef struct {
    char host[48];  /* IP or name, IPv6 without brackets */
    uint16_t port;  /* 7394 when the URI gives none */
} jg_pair_addr;

typedef struct {
    char host_id[65];  /* 64 lower-case hex digits: jg_hex_decode it for jg_client_init */
    char code[24];     /* the one-time code, for jg_pair */
    char mode[12];     /* offered mode, "" when absent (informational) */
    char name[48];     /* the host's label, "" when absent (cut when longer) */
    uint64_t expires;  /* when the code expires, unix seconds; 0: absent */
    int n_addrs;       /* TCP addresses, in the host's order */
    jg_pair_addr addrs[JG_PAIR_URI_MAX_ADDRS];
    int n_ws;          /* WebSocket URLs (counted, not kept: this SDK dials TCP) */
} jg_pair_uri;

/* Parses a pairing URI into out (no allocation). JG_EIROH: an iroh URI
 * (with a ticket), which needs an iroh client; JG_EARG: not a pairing URI
 * (scheme, version, a missing or bad parameter); JG_ETOOBIG: the code does
 * not fit. Pair with each addrs[i] in turn until one is reachable:
 * jg_pair(&c, u.addrs[i].host, u.addrs[i].port, u.code, name, ...). */
int jg_pair_uri_parse(const char *uri, jg_pair_uri *out);

/* --- operator (MCP JSON-RPC) --- */

/* Opens an operator stream and runs initialize. */
int jg_operator_open(jg_client *c, const char *host, uint16_t port, const char *client_name);
/* One JSON-RPC request; params_json may be NULL. *result spans the result
 * in c->line. JG_ERPC: *result is the error object. */
int jg_rpc(jg_client *c, const char *method, const char *params_json, jg_span *result);
/* tools/call: *text (NUL-terminated, in c->line, valid until the next
 * call) is the result's text, usually JSON. JG_ETOOL: the tool refused,
 * *text is the reason. JG_ERPC: *text is the error message. Either way
 * c->error_code is the host's machine code (data.code), "" if none. */
int jg_call(jg_client *c, const char *tool, const char *args_json, const char **text,
            size_t *len);

/* Builds a tools/call request in c->line, for wrappers of your own (the
 * generated jg_op_* in jg_api.h use it): after jg_call_begin, write the
 * arguments value (an object) with the jg_jw_* writer on w, then
 * jg_call_end sends it and reads the answer as jg_call does. timeout_ms:
 * the receive timeout this call needs at least (0: c->timeout_ms). */
int jg_call_begin(jg_client *c, jg_jw *w, const char *tool);
int jg_call_end(jg_client *c, jg_jw *w, uint32_t timeout_ms, const char **text, size_t *len);

/* Typed tools: every operator tool has jg_op_<tool>() in jg_api.h
 * (included below). These shortcuts stay. project: a project name or root, or NULL for the host's
 * default. */
int jg_team_status(jg_client *c, const char *project, const char **text, size_t *len);
int jg_task_list(jg_client *c, const char *project, const char *status, const char **text,
                 size_t *len);
/* Tasks waiting for approval (task_list status=approval). */
int jg_reviews(jg_client *c, const char *project, const char **text, size_t *len);
int jg_review_approve(jg_client *c, const char *project, const char *task, const char *note,
                      const char **text, size_t *len);
int jg_review_reject(jg_client *c, const char *project, const char *task, const char *reason,
                     const char **text, size_t *len);
/* Long-polls events (cursor NULL the first time, then the answer's
 * "cursor"); waits up to timeout_s (1..60) for something to happen. */
int jg_events_wait(jg_client *c, const char *project, const char *cursor, int timeout_s,
                   const char **text, size_t *len);

/* --- helpers --- */

/* Lowercase hex of n bytes into out (2n + 1 bytes). */
void jg_hex_encode(const uint8_t *b, size_t n, char *out);
/* Exactly 2n hex digits into n bytes: JG_OK or JG_EARG. */
int jg_hex_decode(const char *hex, uint8_t *out, size_t n);
/* The device id of a seed (its ed25519 public key). */
void jg_device_id(const uint8_t seed[32], uint8_t id[32]);
/* A short English name for an error code. */
const char *jg_strerror(int err);

#ifdef __cplusplus
}
#endif

/* A wrapper for every operator tool (generated from the API spec). */
#include "jg_api.h"

#endif
