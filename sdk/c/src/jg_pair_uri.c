/* jonggrang C SDK: the pairing URI (MIT). See jonggrang.h and
 * docs/protocol.md, "Pairing URI". No malloc: everything lands in the
 * caller's jg_pair_uri. */
#include <string.h>

#include "jonggrang.h"

static int hexval(char c)
{
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

/* Decodes n bytes of a query value (%XX, '+' as a space) into out (cap
 * bytes, NUL-terminated); out NULL only checks it. Returns the length,
 * JG_EARG for a bad escape, JG_ETOOBIG when it does not fit. */
static int decode(const char *s, size_t n, char *out, size_t cap)
{
    size_t i = 0, len = 0;
    while (i < n) {
        int ch;
        if (s[i] == '%') {
            int hi, lo;
            if (i + 2 >= n) return JG_EARG;
            hi = hexval(s[i + 1]);
            lo = hexval(s[i + 2]);
            if (hi < 0 || lo < 0) return JG_EARG;
            ch = hi * 16 + lo;
            i += 3;
        } else {
            ch = s[i] == '+' ? ' ' : (unsigned char)s[i];
            i++;
        }
        if (out) {
            if (len + 1 >= cap) return JG_ETOOBIG;
            out[len] = (char)ch;
        }
        len++;
    }
    if (out) out[len] = 0;
    return (int)len;
}

static int is_key(const char *k, size_t n, const char *want)
{
    return strlen(want) == n && memcmp(k, want, n) == 0;
}

/* "HOST:PORT", "[V6]:PORT" or a bare host (port JG default 7394). */
static int split_addr(const char *a, jg_pair_addr *out)
{
    const char *host = a, *colon = NULL;
    size_t hn;
    long port = 7394;
    if (a[0] == '[') {
        const char *end = strchr(a, ']');
        if (!end) return JG_EARG;
        host = a + 1;
        hn = (size_t)(end - host);
        if (end[1] == ':') colon = end + 1;
        else if (end[1]) return JG_EARG;
    } else {
        colon = strrchr(a, ':');
        if (colon && strchr(a, ':') != colon) colon = NULL; /* a bare IPv6 */
        hn = colon ? (size_t)(colon - a) : strlen(a);
    }
    if (colon) {
        const char *p = colon + 1;
        port = 0;
        if (!*p) return JG_EARG;
        for (; *p; p++) {
            if (*p < '0' || *p > '9') return JG_EARG;
            port = port * 10 + (*p - '0');
            if (port > 65535) return JG_EARG;
        }
        if (port == 0) return JG_EARG;
    }
    if (hn == 0 || hn >= sizeof out->host) return JG_EARG;
    memcpy(out->host, host, hn);
    out->host[hn] = 0;
    out->port = (uint16_t)port;
    return JG_OK;
}

enum { K_V, K_TICKET, K_CODE, K_MODE, K_NAME, K_EXPIRES, K_LITE, K_HOST, K_N };
static const char *const KEYS[K_N] = {"v", "ticket", "code", "mode", "name", "expires", "lite", "host"};

int jg_pair_uri_parse(const char *uri, jg_pair_uri *out)
{
    static const char PREFIX[] = "jonggrang://pair";
    const char *s, *end, *p;
    const char *val[K_N] = {0};
    size_t vlen[K_N] = {0};
    char tmp[128];
    size_t i;
    int r;
    long long v;

    if (!uri || !out) return JG_EARG;
    memset(out, 0, sizeof *out);
    s = uri;
    while (*s == ' ' || *s == '\t' || *s == '\r' || *s == '\n') s++;
    end = s + strlen(s);
    if ((p = strchr(s, '#')) != NULL) end = p;
    while (end > s && (end[-1] == ' ' || end[-1] == '\t' || end[-1] == '\r' || end[-1] == '\n')) end--;
    if ((size_t)(end - s) < sizeof PREFIX - 1) return JG_EARG;
    for (i = 0; i < sizeof PREFIX - 1; i++) {
        char c = s[i];
        if (c >= 'A' && c <= 'Z') c = (char)(c - 'A' + 'a');
        if (c != PREFIX[i]) return JG_EARG;
    }
    p = s + sizeof PREFIX - 1;
    if (p < end && *p == '/') p++;
    if (p < end && *p != '?') return JG_EARG;
    if (p < end) p++;

    /* One pass: remember the first value of each key, keep addr, count ws,
     * check every escape. */
    while (p < end) {
        const char *amp = memchr(p, '&', (size_t)(end - p));
        const char *pe = amp ? amp : end;
        const char *eq = memchr(p, '=', (size_t)(pe - p));
        const char *k = p, *vv = eq ? eq + 1 : pe;
        size_t kn = (size_t)((eq ? eq : pe) - p), vn = (size_t)(pe - vv);
        p = amp ? amp + 1 : end;
        if (kn == 0) continue;
        if (is_key(k, kn, "addr") || is_key(k, kn, "ws")) {
            r = decode(vv, vn, tmp, sizeof tmp);
            if (r == JG_ETOOBIG && is_key(k, kn, "ws")) r = decode(vv, vn, NULL, 0);
            if (r < 0) return r;
            if (r == 0) continue;
            if (is_key(k, kn, "ws")) {
                out->n_ws++;
            } else if (out->n_addrs < JG_PAIR_URI_MAX_ADDRS) {
                if (split_addr(tmp, &out->addrs[out->n_addrs]) != JG_OK) return JG_EARG;
                out->n_addrs++;
            }
            continue;
        }
        for (i = 0; i < K_N; i++) {
            if (!is_key(k, kn, KEYS[i])) continue;
            if (decode(vv, vn, NULL, 0) < 0) return JG_EARG;
            if (!val[i]) {
                val[i] = vv;
                vlen[i] = vn;
            }
        }
    }
#define GET(K, BUF, CAP) (val[K] && vlen[K] ? decode(val[K], vlen[K], BUF, CAP) : 0)

    r = GET(K_V, tmp, sizeof tmp);
    if (r <= 0) return JG_EARG;
    for (v = 0, i = 0; tmp[i]; i++) {
        if (tmp[i] < '0' || tmp[i] > '9' || v > 1000) return JG_EARG;
        v = v * 10 + (tmp[i] - '0');
    }
    if (v != 1) return JG_EARG; /* 0, or newer than this SDK: update it */
    r = GET(K_CODE, out->code, sizeof out->code);
    if (r < 0) return r;
    if (r == 0) return JG_EARG;
    r = GET(K_MODE, out->mode, sizeof out->mode);
    if (r == JG_ETOOBIG) return JG_EARG;
    if (r > 0 && strcmp(out->mode, "read-only") && strcmp(out->mode, "control") &&
        strcmp(out->mode, "full")) {
        return JG_EARG;
    }
    r = GET(K_EXPIRES, tmp, sizeof tmp);
    if (r < 0) return JG_EARG;
    for (i = 0; r > 0 && tmp[i]; i++) {
        if (tmp[i] < '0' || tmp[i] > '9') return JG_EARG;
        out->expires = out->expires * 10 + (tmp[i] - '0');
    }
    r = GET(K_LITE, tmp, sizeof tmp);
    if (r != 1 || tmp[0] != '1') {
        /* An iroh URI (or one without a ticket either). */
        return val[K_TICKET] && vlen[K_TICKET] ? JG_EIROH : JG_EARG;
    }
    r = GET(K_HOST, out->host_id, sizeof out->host_id);
    if (r != 64) return JG_EARG;
    for (i = 0; i < 64; i++) {
        char c = out->host_id[i];
        if (hexval(c) < 0) return JG_EARG;
        if (c >= 'A' && c <= 'F') out->host_id[i] = (char)(c - 'A' + 'a');
    }
    if (out->n_addrs == 0 && out->n_ws == 0) return JG_EARG;
    /* The host's label is only shown: cut a long one at a UTF-8 boundary. */
    if (val[K_NAME] && vlen[K_NAME]) {
        r = decode(val[K_NAME], vlen[K_NAME], tmp, sizeof tmp);
        if (r == JG_ETOOBIG) r = 0;
        if (r > 0) {
            size_t n = (size_t)r < sizeof out->name - 1 ? (size_t)r : sizeof out->name - 1;
            while (n > 0 && n < (size_t)r && ((unsigned char)tmp[n] & 0xc0) == 0x80) n--;
            memcpy(out->name, tmp, n);
            out->name[n] = 0;
        }
    }
#undef GET
    return JG_OK;
}
