/* Unit tests: the lite handshake against the vectors shared with the Rust
 * crate jonggrang-sdk-core, SHA-256, and the JSON writer and reader.
 * Usage: test_lite tests/lite_vectors.txt */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "jg_crypto.h"
#include "jonggrang.h"

static int failures;

#define CHECK(cond)                                                           \
    do {                                                                      \
        if (!(cond)) {                                                        \
            fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
            failures++;                                                       \
        }                                                                     \
    } while (0)

/* --- the vector file --- */

#define MAXV 24
static char names[MAXV][40];
static uint8_t values[MAXV][512];
static size_t sizes[MAXV];
static int nvec;

static void load(const char *path)
{
    FILE *f = fopen(path, "r");
    char line[2048];
    if (!f) {
        perror(path);
        exit(2);
    }
    while (fgets(line, sizeof line, f)) {
        char *eq = strchr(line, '=');
        size_t n;
        if (line[0] == '#' || !eq || nvec == MAXV) {
            continue;
        }
        *eq = 0;
        n = strcspn(eq + 1, "\r\n");
        eq[1 + n] = 0;
        if (strlen(line) >= sizeof names[nvec]) {
            continue;
        }
        memcpy(names[nvec], line, strlen(line) + 1);
        sizes[nvec] = n / 2;
        if (n % 2 || n / 2 > sizeof values[nvec] ||
            jg_hex_decode(eq + 1, values[nvec], n / 2) != JG_OK) {
            fprintf(stderr, "bad vector %s\n", line);
            exit(2);
        }
        nvec++;
    }
    fclose(f);
}

static const uint8_t *vec(const char *name, size_t *n)
{
    int i;
    for (i = 0; i < nvec; i++) {
        if (strcmp(names[i], name) == 0) {
            if (n) {
                *n = sizes[i];
            }
            return values[i];
        }
    }
    fprintf(stderr, "missing vector %s\n", name);
    exit(2);
}

static int same(const uint8_t *a, const uint8_t *b, size_t n)
{
    return memcmp(a, b, n) == 0;
}

/* --- tests --- */

static void test_sha256(void)
{
    static const uint8_t abc[32] = {0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40,
                                    0xde, 0x5d, 0xae, 0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17,
                                    0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad};
    uint8_t out[32];
    char hex[65];
    jg_sha256_ctx c;
    uint8_t million[1000];
    int i;
    jg_sha256_init(&c);
    jg_sha256_update(&c, "abc", 3);
    jg_sha256_final(&c, out);
    CHECK(same(out, abc, 32));
    /* one million 'a' (FIPS 180 example), fed in odd pieces */
    memset(million, 'a', sizeof million);
    jg_sha256_init(&c);
    for (i = 0; i < 1000; i++) {
        jg_sha256_update(&c, million, 999);
        jg_sha256_update(&c, million, 1);
    }
    jg_sha256_final(&c, out);
    jg_hex_encode(out, 32, hex);
    CHECK(strcmp(hex, "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0") == 0);
}

static void test_keys(void)
{
    /* RFC 8032 section 7.1, test 1 */
    uint8_t seed[32], want[32], got[32];
    jg_hex_decode("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60", seed, 32);
    jg_hex_decode("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a", want, 32);
    jg_device_id(seed, got);
    CHECK(same(got, want, 32));
    jg_device_id(vec("device_seed", NULL), got);
    CHECK(same(got, vec("device_id", NULL), 32));
    jg_device_id(vec("host_seed", NULL), got);
    CHECK(same(got, vec("host_id", NULL), 32));
    jg_lite_x25519_secret(got, vec("device_seed", NULL));
    CHECK(same(got, vec("device_x25519_secret", NULL), 32));
    jg_ed25519_to_x25519(got, vec("host_id", NULL));
    CHECK(same(got, vec("host_x25519_public", NULL), 32));
}

static void test_handshake(void)
{
    jg_lite_hs hs;
    jg_lite_transport t;
    uint8_t out[512], msg[512];
    size_t n, want_n, len, body_len, reason_len;
    uint32_t code;
    const char *reason;
    uint8_t type, *body;
    const uint8_t *want;
    char alpn[64];

    want = vec("alpn", &n);
    memcpy(alpn, want, n);
    alpn[n] = 0;
    CHECK(strcmp(alpn, JG_ALPN_OPERATOR) == 0);

    CHECK(jg_lite_begin(&hs, vec("device_seed", NULL), vec("host_id", NULL),
                        vec("device_ephemeral", NULL)) == JG_OK);
    CHECK(jg_lite_hello(&hs, alpn, 2048, out, sizeof out, &n) == JG_OK);
    want = vec("hello", &want_n);
    CHECK(n == want_n && n == 152 && same(out, want, n));

    want = vec("reply", &want_n);
    memcpy(msg, want, want_n);
    CHECK(jg_lite_finish(&hs, msg, want_n, &t, &code, &reason, &reason_len) == JG_OK);
    CHECK(same(t.hash, vec("handshake_hash", NULL), 32));
    CHECK(t.send_max == 4096 && t.recv_max == 2048);
    CHECK(jg_lite_max_data(&t) == 4096 - 16 - 1);

    /* device -> host */
    want = vec("device_data_plain", &n);
    CHECK(jg_lite_seal(&t, JG_LITE_RECORD_DATA, NULL, 0, want, n, out, sizeof out, &len) ==
          JG_OK);
    want = vec("device_data_record", &want_n);
    CHECK(len == want_n && same(out, want, len));

    /* host -> device */
    want = vec("host_data_record", &want_n);
    memcpy(msg, want, want_n);
    CHECK(jg_lite_open(&t, msg + 2, want_n - 2, &type, &body, &body_len) == JG_OK);
    want = vec("host_data_plain", &n);
    CHECK(type == JG_LITE_RECORD_DATA && body_len == n && same(body, want, n));

    want = vec("host_close_record", &want_n);
    memcpy(msg, want, want_n);
    CHECK(jg_lite_open(&t, msg + 2, want_n - 2, &type, &body, &body_len) == JG_OK);
    CHECK(type == JG_LITE_RECORD_CLOSE && body_len == 4 + 19);
    CHECK(body[3] == 2 && memcmp(body + 4, "revoked by the host", 19) == 0);

    /* a replayed record fails (the nonce moved on) */
    want = vec("host_close_record", &want_n);
    memcpy(msg, want, want_n);
    CHECK(jg_lite_open(&t, msg + 2, want_n - 2, &type, &body, &body_len) == JG_EDECRYPT);

    /* the refusal */
    CHECK(jg_lite_begin(&hs, vec("device_seed", NULL), vec("host_id", NULL),
                        vec("device_ephemeral", NULL)) == JG_OK);
    CHECK(jg_lite_hello(&hs, alpn, 2048, out, sizeof out, &n) == JG_OK);
    want = vec("refused_reply", &want_n);
    memcpy(msg, want, want_n);
    CHECK(jg_lite_finish(&hs, msg, want_n, &t, &code, &reason, &reason_len) == JG_EREFUSED);
    CHECK(code == 1 && reason_len == 10 && memcmp(reason, "not paired", 10) == 0);

    /* a tampered reply fails to authenticate */
    CHECK(jg_lite_begin(&hs, vec("device_seed", NULL), vec("host_id", NULL),
                        vec("device_ephemeral", NULL)) == JG_OK);
    CHECK(jg_lite_hello(&hs, alpn, 2048, out, sizeof out, &n) == JG_OK);
    want = vec("reply", &want_n);
    memcpy(msg, want, want_n);
    msg[want_n - 1] ^= 1;
    CHECK(jg_lite_finish(&hs, msg, want_n, &t, &code, &reason, &reason_len) == JG_EDECRYPT);

    /* the wrong host key fails too */
    CHECK(jg_lite_begin(&hs, vec("device_seed", NULL), vec("device_id", NULL),
                        vec("device_ephemeral", NULL)) == JG_OK);
    CHECK(jg_lite_hello(&hs, alpn, 2048, out, sizeof out, &n) == JG_OK);
    want = vec("reply", &want_n);
    memcpy(msg, want, want_n);
    CHECK(jg_lite_finish(&hs, msg, want_n, &t, &code, &reason, &reason_len) == JG_EDECRYPT);

    /* arguments */
    CHECK(jg_lite_begin(&hs, vec("device_seed", NULL), vec("host_id", NULL),
                        vec("device_ephemeral", NULL)) == JG_OK);
    CHECK(jg_lite_hello(&hs, alpn, 512, out, sizeof out, &n) == JG_EARG);
    CHECK(jg_lite_hello(&hs, alpn, 2048, out, 100, &n) == JG_ETOOBIG);
}

static void test_json(void)
{
    const char *js =
        "{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{\"content\":[{\"type\":\"text\","
        "\"text\":\"[{\\\"id\\\":\\\"a\\\"},{\\\"id\\\":\\\"b \\\\u00e9 \\\\ud83d\\\\ude00\\\"}]\"}],"
        "\"isError\":false, \"nested\": {\"x\": [1, [2, \"]\"], {\"y\": null}]}}}";
    jg_span v, item;
    char buf[256], text[256];
    long long id;
    int b, n;
    size_t pos = 0, count = 0;
    jg_jw w;

    CHECK(jg_json_get(js, strlen(js), "id", &v) && jg_json_int(v, &id) && id == 7);
    CHECK(jg_json_get(js, strlen(js), "result.isError", &v) && jg_json_bool(v, &b) && !b);
    CHECK(jg_json_get(js, strlen(js), "result.nested.x.2.y", &v) && jg_json_type(v) == 'z');
    CHECK(jg_json_get(js, strlen(js), "result.nested.x.1.1", &v) && jg_json_eq(v, "]"));
    CHECK(!jg_json_get(js, strlen(js), "result.missing", &v));
    CHECK(!jg_json_get(js, strlen(js), "result.content.3", &v));
    CHECK(jg_json_get(js, strlen(js), "result.content.0.text", &v));
    n = jg_json_str(v, text, sizeof text);
    CHECK(n > 0);
    /* the text is JSON itself: an array of tasks */
    CHECK(jg_json_get(text, (size_t)n, "", &v) && jg_json_type(v) == 'a');
    while (jg_json_next(v, &pos, &item)) {
        count++;
    }
    CHECK(count == 2);
    CHECK(jg_json_get(text, (size_t)n, "1.id", &v));
    n = jg_json_str(v, buf, sizeof buf);
    CHECK(n == 9 && strcmp(buf, "b \xc3\xa9 \xf0\x9f\x98\x80") == 0);
    CHECK(jg_json_str(v, buf, 4) == JG_ETOOBIG);

    jg_jw_init(&w, buf, sizeof buf);
    jg_jw_open(&w, '{');
    jg_jw_kstr(&w, "s", "a\"b\\c\n\x01");
    jg_jw_kint(&w, "n", -42);
    jg_jw_key(&w, "a");
    jg_jw_open(&w, '[');
    jg_jw_bool(&w, 1);
    jg_jw_int(&w, 0);
    jg_jw_close(&w, ']');
    jg_jw_kstr(&w, "skipped", NULL);
    jg_jw_close(&w, '}');
    CHECK(jg_jw_finish(&w) == JG_OK);
    CHECK(strcmp(buf, "{\"s\":\"a\\\"b\\\\c\\n\\u0001\",\"n\":-42,\"a\":[true,0]}") == 0);
    CHECK(jg_json_get(buf, strlen(buf), "s", &v) && jg_json_str(v, text, sizeof text) == 7 &&
          strcmp(text, "a\"b\\c\n\x01") == 0);

    jg_jw_init(&w, buf, 8);
    jg_jw_kstr(&w, "long", "value");
    CHECK(jg_jw_finish(&w) == JG_ETOOBIG && strlen(buf) == 7);
}

int main(int argc, char **argv)
{
    if (argc != 2) {
        fprintf(stderr, "usage: %s lite_vectors.txt\n", argv[0]);
        return 2;
    }
    load(argv[1]);
    test_sha256();
    test_keys();
    test_handshake();
    test_json();
    if (failures) {
        fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    printf("test_lite: all checks passed\n");
    return 0;
}
