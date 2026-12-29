/* Coverage of the operator API: every tool in the spec
 * (docs/api/jonggrang-api.json) has a jg_op_<tool>() wrapper, and the
 * wrappers build the requests the spec names. Fails when the spec gains a
 * tool the SDK lacks: run python3 crates/jonggrang-sdk/gen/gen_api.py.
 * Usage: test_api ../../docs/api/jonggrang-api.json */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "jonggrang.h"

static int failures;

#define CHECK(cond)                                                           \
    do {                                                                      \
        if (!(cond)) {                                                        \
            fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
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

static int in_sdk(const char *name)
{
    int i;
    for (i = 0; i < JG_OP_TOOL_COUNT; i++) {
        if (strcmp(jg_op_tool_names[i], name) == 0) {
            return 1;
        }
    }
    return 0;
}

static void test_coverage(const char *spec_path)
{
    size_t n, pos = 0;
    char *js = slurp(spec_path, &n);
    jg_span tools, t, v;
    char name[64];
    int count = 0;
    CHECK(jg_json_get(js, n, "operator.tools", &tools) && jg_json_type(tools) == 'a');
    while (jg_json_next(tools, &pos, &t)) {
        CHECK(jg_json_get(t.p, t.n, "name", &v) && jg_json_str(v, name, sizeof name) > 0);
        if (!in_sdk(name)) {
            fprintf(stderr, "the C SDK has no jg_op_%s: run python3 crates/jonggrang-sdk/gen/gen_api.py\n",
                    name);
            failures++;
        }
        count++;
    }
    if (count != JG_OP_TOOL_COUNT) {
        fprintf(stderr, "the spec has %d tools, the C SDK %d\n", count, JG_OP_TOOL_COUNT);
        failures++;
    }
    free(js);
}

/* The wrappers build their request in c->line before sending: on a client
 * that is not open, the send fails (JG_ESTATE) and the request stays there. */
static uint8_t rx[1026], tx[256];
static char line[2048];

static int no_random(void *ctx, uint8_t *buf, size_t len)
{
    (void)ctx;
    memset(buf, 0, len);
    return 0;
}

static const char *request(int r)
{
    CHECK(r == JG_ESTATE);
    line[strcspn(line, "\n")] = 0;
    return line;
}

static void test_requests(void)
{
    static const uint8_t zero[32];
    static const jg_transport io;
    jg_client c;
    const char *text;
    size_t len;
    const char *keys[] = {"ctrl+c", "enter", NULL};
    jg_layout_args lay = {0};
    jg_pane_keys_args pk = {0};
    jg_agent_prompt_args ap = {0};
    jg_team_set_args ts = {0};
    jg_candi_call_args cc = {0};
    jg_pane_send_args ps = {0};
    jg_task_get_args tg = {0};

    CHECK(jg_client_init(&c, &io, no_random, NULL, zero, zero, rx, sizeof rx, tx, sizeof tx, line,
                         sizeof line) == JG_OK);
    c.next_id = 7;

    CHECK(strcmp(request(jg_op_projects_list(&c, &text, &len)),
                 "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":"
                 "{\"name\":\"projects_list\",\"arguments\":{}}}") == 0);

    lay.preset = "main-left";
    lay.tab = "w1:t1";
    lay.save = JG_TRUE;
    lay.project = "demo";
    CHECK(strstr(request(jg_op_layout(&c, &lay, &text, &len)),
                 "\"name\":\"layout\",\"arguments\":{\"preset\":\"main-left\",\"tab\":\"w1:t1\","
                 "\"project\":\"demo\",\"save\":true}}}") != NULL);

    pk.keys = keys;
    pk.pane = "w1:p2";
    CHECK(strstr(request(jg_op_pane_keys(&c, &pk, &text, &len)),
                 "\"arguments\":{\"keys\":[\"ctrl+c\",\"enter\"],\"pane\":\"w1:p2\"}") != NULL);

    ap.agent = "worker-1";
    ap.text = "say \"hi\"\n";
    ap.wait = 5;
    CHECK(strstr(request(jg_op_agent_prompt(&c, &ap, &text, &len)),
                 "\"arguments\":{\"agent\":\"worker-1\",\"text\":\"say \\\"hi\\\"\\n\",\"wait\":5}") !=
          NULL);

    /* Zero is sent only with has_; JG_FALSE sends false. */
    ts.workers = 0;
    ts.has_workers = 1;
    ts.global = JG_FALSE;
    request(jg_op_team_set(&c, &ts, &text, &len));
    CHECK(strstr(line, "\"workers\":0") && strstr(line, "\"global\":false") &&
          !strstr(line, "max_agents"));

    ps.pane = "w1:p1";
    ps.text = "ls";
    CHECK(strstr(request(jg_op_pane_send(&c, &ps, &text, &len)),
                 "\"arguments\":{\"pane\":\"w1:p1\",\"text\":\"ls\"}") != NULL);

    cc.method = "pane.list";
    cc.params_json = "{\"workspace\":\"w1\"}";
    CHECK(strstr(request(jg_op_candi_call(&c, &cc, &text, &len)),
                 "\"arguments\":{\"method\":\"pane.list\",\"params\":{\"workspace\":\"w1\"}}}}") !=
          NULL);

    /* A required field missing: JG_EARG before anything is built. */
    CHECK(jg_op_task_get(&c, &tg, &text, &len) == JG_EARG);
    CHECK(jg_op_task_get(&c, NULL, &text, &len) == JG_EARG);
    /* No required field: args may be NULL. */
    CHECK(strstr(request(jg_op_team_status(&c, NULL, &text, &len)), "\"arguments\":{}") != NULL);

    /* A request larger than the line buffer. */
    {
        static char big[3000];
        jg_notify_args nt = {0};
        memset(big, 'x', sizeof big - 1);
        nt.title = big;
        CHECK(jg_op_notify(&c, &nt, &text, &len) == JG_ETOOBIG);
    }
}

int main(int argc, char **argv)
{
    if (argc != 2) {
        fprintf(stderr, "usage: %s jonggrang-api.json\n", argv[0]);
        return 2;
    }
    test_coverage(argv[1]);
    test_requests();
    if (failures) {
        fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    printf("test_api: all %d tools covered, requests ok\n", JG_OP_TOOL_COUNT);
    return 0;
}
