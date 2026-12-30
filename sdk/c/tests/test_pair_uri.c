/* The pairing URI against the vectors every SDK shares
 * (docs/api/pair-uri-vectors.json). This SDK speaks lite: iroh vectors
 * must give JG_EIROH.
 * Usage: test_pair_uri ../../docs/api/pair-uri-vectors.json */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "jonggrang.h"

static int failures;

#define CHECK(cond, about)                                                    \
    do {                                                                      \
        if (!(cond)) {                                                        \
            fprintf(stderr, "%s:%d: %s: CHECK failed: %s\n", __FILE__, __LINE__, about, #cond); \
            failures++;                                                       \
        }                                                                     \
    } while (0)

static char *slurp(const char *path, size_t *n)
{
    FILE *f = fopen(path, "rb");
    char *buf;
    long size;
    if (!f) {
        perror(path);
        exit(2);
    }
    fseek(f, 0, SEEK_END);
    size = ftell(f);
    fseek(f, 0, SEEK_SET);
    buf = malloc((size_t)size + 1);
    if (!buf || fread(buf, 1, (size_t)size, f) != (size_t)size) {
        fprintf(stderr, "cannot read %s\n", path);
        exit(2);
    }
    fclose(f);
    buf[size] = 0;
    *n = (size_t)size;
    return buf;
}

/* The string at path in the vector ("" when null or absent). */
static void str_at(jg_span obj, const char *path, char *out, size_t cap)
{
    jg_span v;
    out[0] = 0;
    if (jg_json_get(obj.p, obj.n, path, &v) && jg_json_type(v) == 's') {
        jg_json_str(v, out, cap);
    }
}

int main(int argc, char **argv)
{
    size_t n, pos = 0;
    char *js;
    jg_span arr, c;
    char uri[2048], about[256], want[256], got[256];
    int valid = 0, invalid = 0;

    if (argc != 2) {
        fprintf(stderr, "usage: %s pair-uri-vectors.json\n", argv[0]);
        return 2;
    }
    js = slurp(argv[1], &n);

    if (!jg_json_get(js, n, "valid", &arr)) return 2;
    while (jg_json_next(arr, &pos, &c)) {
        jg_pair_uri u;
        jg_span w, addrs, a, e;
        size_t apos = 0;
        long long exp;
        int r, i = 0, nws = 0;
        str_at(c, "about", about, sizeof about);
        str_at(c, "uri", uri, sizeof uri);
        jg_json_get(c.p, c.n, "want", &w);
        str_at(w, "transport", want, sizeof want);
        r = jg_pair_uri_parse(uri, &u);
        valid++;
        if (strcmp(want, "iroh") == 0) {
            CHECK(r == JG_EIROH, about);
            continue;
        }
        CHECK(r == JG_OK, about);
        if (r != JG_OK) continue;
        str_at(w, "host", want, sizeof want);
        CHECK(strcmp(u.host_id, want) == 0, about);
        str_at(w, "code", want, sizeof want);
        CHECK(strcmp(u.code, want) == 0, about);
        str_at(w, "mode", want, sizeof want);
        CHECK(strcmp(u.mode, want) == 0, about);
        str_at(w, "name", want, sizeof want);
        CHECK(strcmp(u.name, want) == 0, about);
        exp = 0;
        if (jg_json_get(w.p, w.n, "expires", &e)) jg_json_int(e, &exp);
        CHECK(u.expires == (uint64_t)exp, about);
        jg_json_get(w.p, w.n, "addrs", &addrs);
        while (jg_json_next(addrs, &apos, &a)) {
            jg_json_str(a, want, sizeof want);
            CHECK(i < u.n_addrs, about);
            if (i < u.n_addrs) {
                const jg_pair_addr *pa = &u.addrs[i];
                snprintf(got, sizeof got, strchr(pa->host, ':') ? "[%s]:%u" : "%s:%u", pa->host,
                         (unsigned)pa->port);
                CHECK(strcmp(got, want) == 0, about);
            }
            i++;
        }
        CHECK(i == u.n_addrs, about);
        apos = 0;
        jg_json_get(w.p, w.n, "ws", &addrs);
        while (jg_json_next(addrs, &apos, &a)) nws++;
        CHECK(nws == u.n_ws, about);
    }

    pos = 0;
    if (!jg_json_get(js, n, "invalid", &arr)) return 2;
    while (jg_json_next(arr, &pos, &c)) {
        jg_pair_uri u;
        int r;
        str_at(c, "about", about, sizeof about);
        str_at(c, "uri", uri, sizeof uri);
        r = jg_pair_uri_parse(uri, &u);
        CHECK(r != JG_OK && r != JG_EIROH, about);
        invalid++;
    }

    /* A bare host gets the default port; a fifth address is ignored. */
    {
        jg_pair_uri u;
        int r = jg_pair_uri_parse(
            "jonggrang://pair?v=1&lite=1&host=EA4A6C63E29C520ABEF5507B132EC5F9954776AEBEBE7B92421EEA691446D22C"
            "&addr=a&addr=b:1&addr=c:2&addr=d:3&addr=e:4&code=X",
            &u);
        CHECK(r == JG_OK, "default port");
        CHECK(u.n_addrs == 4 && u.addrs[0].port == 7394 && strcmp(u.addrs[3].host, "d") == 0,
              "default port");
        CHECK(strcmp(jg_strerror(JG_EIROH), "an iroh pairing URI: needs an iroh client") == 0,
              "strerror");
    }

    free(js);
    if (failures) {
        fprintf(stderr, "test_pair_uri: %d failure(s)\n", failures);
        return 1;
    }
    printf("test_pair_uri: %d valid and %d invalid vectors OK\n", valid, invalid);
    return 0;
}
