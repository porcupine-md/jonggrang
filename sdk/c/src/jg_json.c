/* jonggrang C SDK: minimal JSON writer and reader (MIT). See jg_json.h. */
#include <string.h>

#include "jg_json.h"
#include "jg_lite.h"

/* --- writer --- */

void jg_jw_init(jg_jw *w, char *buf, size_t cap)
{
    w->buf = buf;
    w->cap = cap;
    w->len = 0;
    w->overflow = cap == 0;
    w->need_comma = 0;
}

static void put(jg_jw *w, char c)
{
    if (w->len + 1 < w->cap) { /* keep room for the NUL */
        w->buf[w->len++] = c;
    } else {
        w->overflow = 1;
    }
}

void jg_jw_raw(jg_jw *w, const char *text)
{
    while (*text) {
        put(w, *text++);
    }
}

static void item(jg_jw *w)
{
    if (w->need_comma) {
        put(w, ',');
    }
    w->need_comma = 1;
}

void jg_jw_open(jg_jw *w, char bracket)
{
    item(w);
    put(w, bracket);
    w->need_comma = 0;
}

void jg_jw_close(jg_jw *w, char bracket)
{
    put(w, bracket);
    w->need_comma = 1;
}

static void quoted(jg_jw *w, const char *s)
{
    static const char hex[] = "0123456789abcdef";
    put(w, '"');
    for (; *s; s++) {
        unsigned char c = (unsigned char)*s;
        switch (c) {
        case '"': put(w, '\\'); put(w, '"'); break;
        case '\\': put(w, '\\'); put(w, '\\'); break;
        case '\n': put(w, '\\'); put(w, 'n'); break;
        case '\r': put(w, '\\'); put(w, 'r'); break;
        case '\t': put(w, '\\'); put(w, 't'); break;
        default:
            if (c < 0x20) {
                put(w, '\\'); put(w, 'u'); put(w, '0'); put(w, '0');
                put(w, hex[c >> 4]); put(w, hex[c & 15]);
            } else {
                put(w, (char)c);
            }
        }
    }
    put(w, '"');
}

void jg_jw_key(jg_jw *w, const char *key)
{
    item(w);
    quoted(w, key);
    put(w, ':');
    w->need_comma = 0;
}

void jg_jw_str(jg_jw *w, const char *s)
{
    item(w);
    quoted(w, s);
}

void jg_jw_int(jg_jw *w, long long v)
{
    char tmp[24];
    int i = 0;
    unsigned long long u = v < 0 ? 0ULL - (unsigned long long)v : (unsigned long long)v;
    item(w);
    if (v < 0) {
        put(w, '-');
    }
    do {
        tmp[i++] = (char)('0' + u % 10);
        u /= 10;
    } while (u);
    while (i) {
        put(w, tmp[--i]);
    }
}

void jg_jw_bool(jg_jw *w, int v)
{
    item(w);
    jg_jw_raw(w, v ? "true" : "false");
}

void jg_jw_kstr(jg_jw *w, const char *key, const char *s)
{
    if (s) {
        jg_jw_key(w, key);
        jg_jw_str(w, s);
    }
}

void jg_jw_kint(jg_jw *w, const char *key, long long v)
{
    jg_jw_key(w, key);
    jg_jw_int(w, v);
}

int jg_jw_finish(jg_jw *w)
{
    if (w->cap) {
        w->buf[w->len < w->cap ? w->len : w->cap - 1] = 0;
    }
    return w->overflow ? JG_ETOOBIG : JG_OK;
}

/* --- reader --- */

#define BAD ((size_t)-1)

static size_t ws(const char *js, size_t len, size_t i)
{
    while (i < len && (js[i] == ' ' || js[i] == '\t' || js[i] == '\n' || js[i] == '\r')) {
        i++;
    }
    return i;
}

/* Index after the string starting at js[i] == '"'. */
static size_t skip_string(const char *js, size_t len, size_t i)
{
    for (i++; i < len; i++) {
        if (js[i] == '\\') {
            i++;
        } else if (js[i] == '"') {
            return i + 1;
        }
    }
    return BAD;
}

/* Index after the value starting at js[i] (no leading whitespace). */
static size_t skip_value(const char *js, size_t len, size_t i)
{
    size_t depth = 0;
    if (i >= len) {
        return BAD;
    }
    if (js[i] == '"') {
        return skip_string(js, len, i);
    }
    if (js[i] != '{' && js[i] != '[') {
        size_t s = i;
        while (i < len && js[i] != ',' && js[i] != '}' && js[i] != ']' && js[i] != ' ' &&
               js[i] != '\n' && js[i] != '\r' && js[i] != '\t' && js[i] != ':') {
            i++;
        }
        return i > s ? i : BAD;
    }
    while (i < len) {
        char c = js[i];
        if (c == '"') {
            i = skip_string(js, len, i);
            if (i == BAD) {
                return BAD;
            }
            continue;
        }
        if (c == '{' || c == '[') {
            depth++;
        } else if (c == '}' || c == ']') {
            if (--depth == 0) {
                return i + 1;
            }
        }
        i++;
    }
    return BAD;
}

char jg_json_type(jg_span v)
{
    if (!v.p || v.n == 0) {
        return 0;
    }
    switch (v.p[0]) {
    case '"': return 's';
    case '{': return 'o';
    case '[': return 'a';
    case 't': return 't';
    case 'f': return 'f';
    case 'n': return 'z';
    default: return (v.p[0] == '-' || (v.p[0] >= '0' && v.p[0] <= '9')) ? 'n' : 0;
    }
}

int jg_json_next(jg_span arr, size_t *pos, jg_span *item)
{
    const char *js = arr.p;
    size_t len = arr.n, i = *pos, end;
    if (jg_json_type(arr) != 'a' && jg_json_type(arr) != 'o') {
        return 0;
    }
    if (i == 0) {
        i = 1;
    }
    i = ws(js, len, i);
    if (i < len && js[i] == ',') {
        i = ws(js, len, i + 1);
    }
    if (i >= len || js[i] == ']' || js[i] == '}') {
        return 0;
    }
    if (js[0] == '{') { /* objects: skip the key, yield the value */
        i = skip_string(js, len, i);
        if (i == BAD) {
            return 0;
        }
        i = ws(js, len, i);
        if (i >= len || js[i] != ':') {
            return 0;
        }
        i = ws(js, len, i + 1);
    }
    end = skip_value(js, len, i);
    if (end == BAD) {
        return 0;
    }
    item->p = js + i;
    item->n = end - i;
    *pos = end;
    return 1;
}

static int seg_is_index(const char *seg, size_t n, size_t *idx)
{
    size_t i, v = 0;
    if (n == 0) {
        return 0;
    }
    for (i = 0; i < n; i++) {
        if (seg[i] < '0' || seg[i] > '9') {
            return 0;
        }
        v = v * 10 + (size_t)(seg[i] - '0');
    }
    *idx = v;
    return 1;
}

int jg_json_get(const char *js, size_t len, const char *path, jg_span *out)
{
    size_t i = ws(js, len, 0), end;
    jg_span cur;
    end = skip_value(js, len, i);
    if (end == BAD) {
        return 0;
    }
    cur.p = js + i;
    cur.n = end - i;
    while (*path) {
        const char *dot = strchr(path, '.');
        size_t n = dot ? (size_t)(dot - path) : strlen(path);
        size_t pos = 0, idx = 0, k = 0;
        jg_span it;
        int found = 0;
        if (jg_json_type(cur) == 'a' && seg_is_index(path, n, &idx)) {
            while (jg_json_next(cur, &pos, &it)) {
                if (k++ == idx) {
                    found = 1;
                    break;
                }
            }
        } else if (jg_json_type(cur) == 'o') {
            size_t j = ws(cur.p, cur.n, 1);
            while (j < cur.n && cur.p[j] == '"') {
                size_t ke = skip_string(cur.p, cur.n, j), ve;
                int match;
                if (ke == BAD) {
                    return 0;
                }
                match = ke - j - 2 == n && memcmp(cur.p + j + 1, path, n) == 0;
                j = ws(cur.p, cur.n, ke);
                if (j >= cur.n || cur.p[j] != ':') {
                    return 0;
                }
                j = ws(cur.p, cur.n, j + 1);
                ve = skip_value(cur.p, cur.n, j);
                if (ve == BAD) {
                    return 0;
                }
                if (match) {
                    it.p = cur.p + j;
                    it.n = ve - j;
                    found = 1;
                    break;
                }
                j = ws(cur.p, cur.n, ve);
                if (j < cur.n && cur.p[j] == ',') {
                    j = ws(cur.p, cur.n, j + 1);
                }
            }
        }
        if (!found) {
            return 0;
        }
        cur = it;
        path += n;
        if (*path == '.') {
            path++;
        }
    }
    *out = cur;
    return 1;
}

static int hexval(char c)
{
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static int hex4(const char *p, unsigned long *out)
{
    int i;
    *out = 0;
    for (i = 0; i < 4; i++) {
        int h = hexval(p[i]);
        if (h < 0) {
            return 0;
        }
        *out = (*out << 4) | (unsigned long)h;
    }
    return 1;
}

int jg_json_str(jg_span v, char *out, size_t cap)
{
    size_t i, o = 0, end;
    if (jg_json_type(v) != 's' || v.n < 2) {
        return JG_EPROTO;
    }
    end = v.n - 1;
    for (i = 1; i < end; i++) {
        char c = v.p[i];
        unsigned long cp;
        if (c == '\\') {
            if (++i >= end) {
                return JG_EPROTO;
            }
            switch (v.p[i]) {
            case 'n': c = '\n'; break;
            case 't': c = '\t'; break;
            case 'r': c = '\r'; break;
            case 'b': c = '\b'; break;
            case 'f': c = '\f'; break;
            case '/': case '\\': case '"': c = v.p[i]; break;
            case 'u':
                if (i + 4 >= end || !hex4(v.p + i + 1, &cp)) {
                    return JG_EPROTO;
                }
                i += 4;
                if (cp >= 0xd800 && cp < 0xdc00 && i + 6 < end && v.p[i + 1] == '\\' &&
                    v.p[i + 2] == 'u') {
                    unsigned long lo;
                    if (hex4(v.p + i + 3, &lo) && lo >= 0xdc00 && lo < 0xe000) {
                        cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
                        i += 6;
                    }
                }
                if (cp >= 0xd800 && cp < 0xe000) {
                    cp = 0xfffd; /* a lone surrogate */
                }
                if (o + 4 >= cap) {
                    return JG_ETOOBIG;
                }
                if (cp < 0x80) {
                    out[o++] = (char)cp;
                } else if (cp < 0x800) {
                    out[o++] = (char)(0xc0 | (cp >> 6));
                    out[o++] = (char)(0x80 | (cp & 0x3f));
                } else if (cp < 0x10000) {
                    out[o++] = (char)(0xe0 | (cp >> 12));
                    out[o++] = (char)(0x80 | ((cp >> 6) & 0x3f));
                    out[o++] = (char)(0x80 | (cp & 0x3f));
                } else {
                    out[o++] = (char)(0xf0 | (cp >> 18));
                    out[o++] = (char)(0x80 | ((cp >> 12) & 0x3f));
                    out[o++] = (char)(0x80 | ((cp >> 6) & 0x3f));
                    out[o++] = (char)(0x80 | (cp & 0x3f));
                }
                continue;
            default:
                return JG_EPROTO;
            }
        }
        if (o + 1 >= cap) {
            return JG_ETOOBIG;
        }
        out[o++] = c;
    }
    if (o >= cap) {
        return JG_ETOOBIG;
    }
    out[o] = 0;
    return (int)o;
}

int jg_json_int(jg_span v, long long *out)
{
    size_t i = 0;
    int neg = 0;
    long long r = 0;
    if (jg_json_type(v) != 'n') {
        return 0;
    }
    if (v.p[0] == '-') {
        neg = 1;
        i = 1;
    }
    if (i >= v.n) {
        return 0;
    }
    for (; i < v.n; i++) {
        if (v.p[i] < '0' || v.p[i] > '9') {
            return 0;
        }
        r = r * 10 + (v.p[i] - '0');
    }
    *out = neg ? -r : r;
    return 1;
}

int jg_json_bool(jg_span v, int *out)
{
    if (v.n == 4 && memcmp(v.p, "true", 4) == 0) {
        *out = 1;
        return 1;
    }
    if (v.n == 5 && memcmp(v.p, "false", 5) == 0) {
        *out = 0;
        return 1;
    }
    return 0;
}

int jg_json_eq(jg_span v, const char *s)
{
    size_t n = strlen(s);
    return jg_json_type(v) == 's' && v.n == n + 2 && memcmp(v.p + 1, s, n) == 0;
}
