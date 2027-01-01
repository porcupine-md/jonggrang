/* jonggrang C SDK: the client over a jg_transport (MIT). See jonggrang.h. */
#include <string.h>

#include "jg_crypto.h"
#include "jonggrang.h"

static const uint8_t STREAM_HEADER[4] = {'J', 'G', 'T', 1};
static const char *const MCP_VERSION = "2025-06-18";

int jg_client_init(jg_client *c, const jg_transport *io, jg_random_fn random, void *random_ctx,
                   const uint8_t seed[32], const uint8_t host_id[32], uint8_t *rx,
                   size_t rx_cap, uint8_t *tx, size_t tx_cap, char *line, size_t line_cap)
{
    if (!c || !io || !random || !seed || !host_id || !rx || !tx || !line ||
        rx_cap < JG_LITE_MIN_RECORD + 2 || tx_cap < 256 || line_cap < 128) {
        return JG_EARG;
    }
    memset(c, 0, sizeof *c);
    c->io = io;
    c->random = random;
    c->random_ctx = random_ctx;
    memcpy(c->seed, seed, 32);
    jg_lite_ed25519_public(c->device_id, seed);
    memcpy(c->host_id, host_id, 32);
    c->rx = rx;
    c->rx_cap = rx_cap;
    c->tx = tx;
    c->tx_cap = tx_cap;
    c->line = line;
    c->line_cap = line_cap;
    c->timeout_ms = 15000;
    c->pair_timeout_ms = 120000;
    c->next_id = 1;
    return JG_OK;
}

static void set_reason(jg_client *c, uint32_t code, const char *r, size_t n)
{
    c->close_code = code;
    if (n >= sizeof c->close_reason) {
        n = sizeof c->close_reason - 1;
    }
    memcpy(c->close_reason, r, n);
    c->close_reason[n] = 0;
}

/* Drops the connection without a close record. */
static void drop(jg_client *c)
{
    if (c->open) {
        c->io->close(c->io->ctx);
    }
    c->open = 0;
    jg_wipe(&c->t, sizeof c->t);
    c->rx_have = c->rec_len = c->pt_off = c->pt_len = c->line_len = 0;
    c->line_skip = 0;
}

static int send_all(jg_client *c, const uint8_t *p, size_t n)
{
    while (n > 0) {
        int r = c->io->send(c->io->ctx, p, n);
        if (r <= 0) {
            return JG_EIO;
        }
        p += r;
        n -= (size_t)r;
    }
    return JG_OK;
}

/* Makes rx start with one complete [len u16][message]; returns its length. */
static int recv_message(jg_client *c, size_t *len)
{
    for (;;) {
        int r;
        if (c->rx_have >= 2) {
            size_t n = ((size_t)c->rx[0] << 8) | c->rx[1];
            if (2 + n > c->rx_cap) {
                return JG_ETOOBIG;
            }
            if (c->rx_have >= 2 + n) {
                *len = n;
                return JG_OK;
            }
        }
        r = c->io->recv(c->io->ctx, c->rx + c->rx_have, c->rx_cap - c->rx_have, c->timeout_ms);
        if (r == 0) {
            return JG_ETIMEOUT;
        }
        if (r < 0) {
            return JG_EIO;
        }
        c->rx_have += (size_t)r;
    }
}

static void consume(jg_client *c, size_t n)
{
    memmove(c->rx, c->rx + n, c->rx_have - n);
    c->rx_have -= n;
}

int jg_open(jg_client *c, const char *host, uint16_t port, const char *alpn)
{
    jg_lite_hs hs;
    uint8_t e[32];
    size_t hello_len, msg_len, reason_len;
    uint32_t code;
    const char *reason;
    uint16_t max_record;
    int r;
    if (c->open) {
        return JG_ESTATE;
    }
    c->close_code = 0;
    c->close_reason[0] = 0;
    if (c->random(c->random_ctx, e, sizeof e) != 0) {
        return JG_EIO;
    }
    r = jg_lite_begin(&hs, c->seed, c->host_id, e);
    jg_wipe(e, sizeof e);
    if (r != JG_OK) {
        jg_wipe(&hs, sizeof hs);
        return r;
    }
    max_record = (uint16_t)(c->rx_cap - 2 > 65535 ? 65535 : c->rx_cap - 2);
    r = jg_lite_hello(&hs, alpn, max_record, c->tx + 2, c->tx_cap - 2, &hello_len);
    if (r != JG_OK) {
        jg_wipe(&hs, sizeof hs);
        return r;
    }
    c->tx[0] = (uint8_t)(hello_len >> 8);
    c->tx[1] = (uint8_t)hello_len;
    if (c->io->connect(c->io->ctx, host, port) != 0) {
        c->io->close(c->io->ctx);
        jg_wipe(&hs, sizeof hs);
        return JG_EIO;
    }
    c->open = 1;
    c->rx_have = c->rec_len = c->pt_off = c->pt_len = c->line_len = 0;
    c->line_skip = 0;
    r = send_all(c, c->tx, 2 + hello_len);
    if (r == JG_OK) {
        r = recv_message(c, &msg_len);
    }
    if (r != JG_OK) {
        jg_wipe(&hs, sizeof hs);
        drop(c);
        return r;
    }
    r = jg_lite_finish(&hs, c->rx + 2, msg_len, &c->t, &code, &reason, &reason_len);
    if (r == JG_EREFUSED) {
        set_reason(c, code, reason, reason_len);
    }
    if (r != JG_OK) {
        drop(c);
        return r;
    }
    consume(c, 2 + msg_len);
    r = jg_write(c, STREAM_HEADER, sizeof STREAM_HEADER);
    if (r != JG_OK) {
        drop(c);
    }
    return r;
}

int jg_write(jg_client *c, const void *data, size_t len)
{
    const uint8_t *p = (const uint8_t *)data;
    size_t room = c->tx_cap - 2 - 1 - JG_LITE_TAG;
    size_t max = jg_lite_max_data(&c->t);
    if (!c->open) {
        return JG_ESTATE;
    }
    if (max > room) {
        max = room;
    }
    while (len > 0) {
        size_t n = len < max ? len : max, out;
        int r = jg_lite_seal(&c->t, JG_LITE_RECORD_DATA, NULL, 0, p, n, c->tx, c->tx_cap, &out);
        if (r == JG_OK) {
            r = send_all(c, c->tx, out);
        }
        if (r != JG_OK) {
            drop(c);
            return r;
        }
        p += n;
        len -= n;
    }
    return JG_OK;
}

/* Makes pt_len > 0: reads and opens the next data record. */
static int fill(jg_client *c)
{
    while (c->pt_len == 0) {
        size_t len, body_len;
        uint8_t type, *body;
        int r;
        if (!c->open) {
            return JG_ESTATE;
        }
        if (c->rec_len) {
            consume(c, c->rec_len);
            c->rec_len = 0;
        }
        r = recv_message(c, &len);
        if (r == JG_ETIMEOUT) {
            return r; /* the connection stays usable */
        }
        if (r == JG_OK) {
            r = jg_lite_open(&c->t, c->rx + 2, len, &type, &body, &body_len);
        }
        if (r != JG_OK) {
            drop(c);
            return r;
        }
        c->rec_len = 2 + len;
        if (type == JG_LITE_RECORD_CLOSE) {
            uint32_t code = ((uint32_t)body[0] << 24) | ((uint32_t)body[1] << 16) |
                            ((uint32_t)body[2] << 8) | body[3];
            set_reason(c, code, (const char *)body + 4, body_len - 4);
            drop(c);
            return code == 0 ? JG_ECLOSED : JG_EREFUSED;
        }
        c->pt_off = (size_t)(body - c->rx);
        c->pt_len = body_len;
    }
    return JG_OK;
}

int jg_read(jg_client *c, uint8_t *buf, size_t cap)
{
    size_t n;
    int r = fill(c);
    if (r != JG_OK) {
        return r;
    }
    n = c->pt_len < cap ? c->pt_len : cap;
    memcpy(buf, c->rx + c->pt_off, n);
    c->pt_off += n;
    c->pt_len -= n;
    return (int)n;
}

int jg_read_line(jg_client *c, const char **line, size_t *len)
{
    for (;;) {
        const uint8_t *p, *nl;
        size_t take;
        int r = fill(c);
        if (r != JG_OK) {
            return r;
        }
        p = c->rx + c->pt_off;
        nl = (const uint8_t *)memchr(p, '\n', c->pt_len);
        take = nl ? (size_t)(nl - p) : c->pt_len;
        if (!c->line_skip) {
            if (c->line_len + take + 1 > c->line_cap) {
                c->line_skip = 1;
            } else {
                memcpy(c->line + c->line_len, p, take);
                c->line_len += take;
            }
        }
        c->pt_off += take + (nl ? 1 : 0);
        c->pt_len -= take + (nl ? 1 : 0);
        if (nl) {
            size_t n = c->line_len;
            int skipped = c->line_skip;
            c->line_len = 0;
            c->line_skip = 0;
            if (skipped) {
                return JG_ETOOBIG;
            }
            if (n > 0 && c->line[n - 1] == '\r') {
                n--;
            }
            c->line[n] = 0;
            if (n == 0) {
                continue; /* blank line */
            }
            *line = c->line;
            *len = n;
            return JG_OK;
        }
    }
}

void jg_close(jg_client *c)
{
    if (c->open) {
        static const uint8_t done[4] = {0, 0, 0, 0};
        size_t out;
        if (jg_lite_seal(&c->t, JG_LITE_RECORD_CLOSE, done, 4, NULL, 0, c->tx, c->tx_cap,
                         &out) == JG_OK) {
            (void)send_all(c, c->tx, out);
        }
    }
    drop(c);
}

/* --- pairing --- */

int jg_pair(jg_client *c, const char *host, uint16_t port, const char *code, const char *name,
            char *mode, size_t mode_cap, uint64_t *expires)
{
    jg_jw w;
    jg_span v;
    const char *line;
    size_t len;
    uint32_t saved = c->timeout_ms;
    int ok = 0, r;
    if (!code || !name) {
        return JG_EARG;
    }
    r = jg_open(c, host, port, JG_ALPN_PAIR);
    if (r != JG_OK) {
        return r;
    }
    jg_jw_init(&w, c->line, c->line_cap);
    jg_jw_open(&w, '{');
    jg_jw_kstr(&w, "code", code);
    jg_jw_kstr(&w, "name", name);
    jg_jw_close(&w, '}');
    jg_jw_raw(&w, "\n");
    if ((r = jg_jw_finish(&w)) != JG_OK || (r = jg_write(c, c->line, w.len)) != JG_OK) {
        jg_close(c);
        return r;
    }
    if (c->pair_timeout_ms > c->timeout_ms) {
        c->timeout_ms = c->pair_timeout_ms;
    }
    r = jg_read_line(c, &line, &len);
    c->timeout_ms = saved;
    if (r != JG_OK) {
        jg_close(c);
        return r;
    }
    if (!jg_json_get(line, len, "ok", &v) || !jg_json_bool(v, &ok)) {
        jg_close(c);
        return JG_EPROTO;
    }
    if (!ok) {
        char *err = c->line;
        int n = 0;
        if (jg_json_get(line, len, "error", &v)) {
            n = jg_json_str(v, err, c->line_cap);
        }
        set_reason(c, JG_CLOSE_REFUSED, n > 0 ? err : "pairing refused",
                   n > 0 ? (size_t)n : strlen("pairing refused"));
        jg_close(c);
        return JG_EREFUSED;
    }
    if (expires) {
        long long e = 0;
        *expires = jg_json_get(line, len, "expires", &v) && jg_json_int(v, &e) && e > 0
                       ? (uint64_t)e
                       : 0;
    }
    if (mode && mode_cap) {
        mode[0] = 0;
        if (jg_json_get(line, len, "mode", &v) && jg_json_str(v, mode, mode_cap) < 0) {
            mode[0] = 0;
        }
    }
    jg_close(c);
    return JG_OK;
}

/* --- operator --- */

/* Writes {"jsonrpc":"2.0",["id":N,]"method":M[,"params":P]}\n from c->line. */
static int send_request(jg_client *c, long long id, const char *method, const char *params)
{
    jg_jw w;
    int r;
    jg_jw_init(&w, c->line, c->line_cap);
    jg_jw_open(&w, '{');
    jg_jw_kstr(&w, "jsonrpc", "2.0");
    if (id > 0) {
        jg_jw_kint(&w, "id", id);
    }
    jg_jw_kstr(&w, "method", method);
    if (params) {
        jg_jw_key(&w, "params");
        jg_jw_raw(&w, params);
        w.need_comma = 1;
    }
    jg_jw_close(&w, '}');
    jg_jw_raw(&w, "\n");
    if ((r = jg_jw_finish(&w)) != JG_OK) {
        return r;
    }
    return jg_write(c, c->line, w.len);
}

/* Reads lines until the answer to id; *msg spans it in c->line. */
static int read_answer(jg_client *c, long long id, jg_span *msg)
{
    for (;;) {
        const char *line;
        size_t len;
        long long got;
        jg_span v;
        int r = jg_read_line(c, &line, &len);
        if (r != JG_OK) {
            return r;
        }
        if (jg_json_get(line, len, "id", &v) && jg_json_int(v, &got) && got == id) {
            msg->p = line;
            msg->n = len;
            return JG_OK;
        }
        /* a notification or another answer: skip it */
    }
}

int jg_rpc(jg_client *c, const char *method, const char *params_json, jg_span *result)
{
    long long id = c->next_id++;
    jg_span msg;
    int r = send_request(c, id, method, params_json);
    if (r == JG_OK) {
        r = read_answer(c, id, &msg);
    }
    if (r != JG_OK) {
        return r;
    }
    if (jg_json_get(msg.p, msg.n, "error", result)) {
        return JG_ERPC;
    }
    if (!jg_json_get(msg.p, msg.n, "result", result)) {
        return JG_EPROTO;
    }
    return JG_OK;
}

int jg_operator_open(jg_client *c, const char *host, uint16_t port, const char *client_name)
{
    char params[192];
    jg_jw w;
    jg_span res;
    int r;
    jg_jw_init(&w, params, sizeof params);
    jg_jw_open(&w, '{');
    jg_jw_kstr(&w, "protocolVersion", MCP_VERSION);
    jg_jw_key(&w, "capabilities");
    jg_jw_open(&w, '{');
    jg_jw_close(&w, '}');
    jg_jw_key(&w, "clientInfo");
    jg_jw_open(&w, '{');
    jg_jw_kstr(&w, "name", client_name ? client_name : "jonggrang-c");
    jg_jw_kstr(&w, "version", JG_SDK_VERSION);
    jg_jw_close(&w, '}');
    jg_jw_close(&w, '}');
    if ((r = jg_jw_finish(&w)) != JG_OK) {
        return JG_EARG;
    }
    if ((r = jg_open(c, host, port, JG_ALPN_OPERATOR)) != JG_OK) {
        return r;
    }
    r = jg_rpc(c, "initialize", params, &res);
    if (r == JG_OK) {
        r = send_request(c, 0, "notifications/initialized", "{}");
    }
    if (r != JG_OK) {
        jg_close(c);
    }
    return r;
}

int jg_call_begin(jg_client *c, jg_jw *w, const char *tool)
{
    c->call_id = c->next_id++;
    jg_jw_init(w, c->line, c->line_cap);
    jg_jw_open(w, '{');
    jg_jw_kstr(w, "jsonrpc", "2.0");
    jg_jw_kint(w, "id", c->call_id);
    jg_jw_kstr(w, "method", "tools/call");
    jg_jw_key(w, "params");
    jg_jw_open(w, '{');
    jg_jw_kstr(w, "name", tool ? tool : "");
    jg_jw_key(w, "arguments");
    return w->overflow ? JG_ETOOBIG : JG_OK;
}

/* The tools/call answer to id: its text into c->line. */
static int call_answer(jg_client *c, long long id, const char **text, size_t *len)
{
    jg_span msg, res, v;
    int r, n, is_error = 0;
    r = read_answer(c, id, &msg);
    if (r != JG_OK) {
        return r;
    }
    c->error_code[0] = '\0';
    if ((jg_json_get(msg.p, msg.n, "result.data.code", &v) ||
         jg_json_get(msg.p, msg.n, "error.data.code", &v)) &&
        jg_json_str(v, c->error_code, sizeof c->error_code) < 0) {
        c->error_code[0] = '\0';
    }
    if (jg_json_get(msg.p, msg.n, "error", &res)) {
        if (jg_json_get(res.p, res.n, "message", &v) &&
            (n = jg_json_str(v, c->line, c->line_cap)) >= 0) {
            *text = c->line;
            *len = (size_t)n;
        }
        return JG_ERPC;
    }
    if (!jg_json_get(msg.p, msg.n, "result", &res)) {
        return JG_EPROTO;
    }
    if (jg_json_get(res.p, res.n, "isError", &v)) {
        (void)jg_json_bool(v, &is_error);
    }
    if (!jg_json_get(res.p, res.n, "content.0.text", &v)) {
        return JG_EPROTO;
    }
    n = jg_json_str(v, c->line, c->line_cap); /* in place: never longer */
    if (n < 0) {
        return n;
    }
    *text = c->line;
    *len = (size_t)n;
    return is_error ? JG_ETOOL : JG_OK;
}

int jg_call_end(jg_client *c, jg_jw *w, uint32_t timeout_ms, const char **text, size_t *len)
{
    uint32_t saved = c->timeout_ms;
    int r;
    if (!text || !len) {
        return JG_EARG;
    }
    *text = "";
    *len = 0;
    w->need_comma = 1;
    jg_jw_close(w, '}');
    jg_jw_close(w, '}');
    jg_jw_raw(w, "\n");
    if ((r = jg_jw_finish(w)) != JG_OK) {
        return r;
    }
    if ((r = jg_write(c, c->line, w->len)) != JG_OK) {
        return r;
    }
    if (timeout_ms > c->timeout_ms) {
        c->timeout_ms = timeout_ms;
    }
    r = call_answer(c, c->call_id, text, len);
    c->timeout_ms = saved;
    return r;
}

int jg_call(jg_client *c, const char *tool, const char *args_json, const char **text,
            size_t *len)
{
    jg_jw w;
    jg_call_begin(c, &w, tool);
    jg_jw_raw(&w, args_json && *args_json ? args_json : "{}");
    return jg_call_end(c, &w, 0, text, len);
}

/* The typed calls of earlier releases, on the generated wrappers. */

int jg_team_status(jg_client *c, const char *project, const char **text, size_t *len)
{
    jg_team_status_args a = {0};
    a.project = project;
    return jg_op_team_status(c, &a, text, len);
}

int jg_task_list(jg_client *c, const char *project, const char *status, const char **text,
                 size_t *len)
{
    jg_task_list_args a = {0};
    a.project = project;
    a.status = status;
    return jg_op_task_list(c, &a, text, len);
}

int jg_reviews(jg_client *c, const char *project, const char **text, size_t *len)
{
    return jg_task_list(c, project, "approval", text, len);
}

int jg_review_approve(jg_client *c, const char *project, const char *task, const char *note,
                      const char **text, size_t *len)
{
    jg_review_approve_args a = {0};
    a.project = project;
    a.task = task;
    a.note = note;
    return jg_op_review_approve(c, &a, text, len);
}

int jg_review_reject(jg_client *c, const char *project, const char *task, const char *reason,
                     const char **text, size_t *len)
{
    jg_review_reject_args a = {0};
    a.project = project;
    a.task = task;
    a.reason = reason;
    return jg_op_review_reject(c, &a, text, len);
}

int jg_events_wait(jg_client *c, const char *project, const char *cursor, int timeout_s,
                   const char **text, size_t *len)
{
    jg_events_wait_args a = {0};
    if (timeout_s < 1) {
        timeout_s = 1;
    }
    if (timeout_s > 60) {
        timeout_s = 60;
    }
    a.project = project;
    a.cursor = cursor;
    a.timeout = timeout_s;
    return jg_op_events_wait(c, &a, text, len);
}

/* --- helpers --- */

void jg_hex_encode(const uint8_t *b, size_t n, char *out)
{
    static const char hex[] = "0123456789abcdef";
    size_t i;
    for (i = 0; i < n; i++) {
        out[2 * i] = hex[b[i] >> 4];
        out[2 * i + 1] = hex[b[i] & 15];
    }
    out[2 * n] = 0;
}

static int nib(char c)
{
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

int jg_hex_decode(const char *hex, uint8_t *out, size_t n)
{
    size_t i;
    if (!hex || strlen(hex) != 2 * n) {
        return JG_EARG;
    }
    for (i = 0; i < n; i++) {
        int hi = nib(hex[2 * i]), lo = nib(hex[2 * i + 1]);
        if (hi < 0 || lo < 0) {
            return JG_EARG;
        }
        out[i] = (uint8_t)((hi << 4) | lo);
    }
    return JG_OK;
}

void jg_device_id(const uint8_t seed[32], uint8_t id[32])
{
    jg_lite_ed25519_public(id, seed);
}

const char *jg_strerror(int err)
{
    switch (err) {
    case JG_OK: return "ok";
    case JG_EIO: return "connection failed or closed";
    case JG_ETIMEOUT: return "timed out";
    case JG_EPROTO: return "protocol error";
    case JG_EDECRYPT: return "authentication failed";
    case JG_EREFUSED: return "refused by the host";
    case JG_ETOOBIG: return "too large for the buffer";
    case JG_EARG: return "bad argument";
    case JG_ERPC: return "JSON-RPC error";
    case JG_ETOOL: return "the tool refused";
    case JG_ESTATE: return "not connected";
    case JG_EKEY: return "invalid key";
    case JG_ECLOSED: return "closed by the host";
    case JG_EIROH: return "an iroh pairing URI: needs an iroh client";
    default: return "unknown error";
    }
}
