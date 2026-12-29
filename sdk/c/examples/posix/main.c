/* jg-posix: the jonggrang C SDK on a PC, against `jonggrang tunnel up
 * --lite` (MIT). Also what the SDK's integration test drives.
 *
 *   jg-posix --addr 127.0.0.1:7394 --host-id HEX [--key FILE] [--project P] COMMAND
 *
 * Commands: id | pair CODE [NAME] | status | tasks [STATUS] | reviews |
 * approve TASK | approve-oldest | reject TASK REASON | events [CURSOR] |
 * call TOOL [ARGS_JSON] | tour
 *
 * tour: one generated jg_op_* call per API group (the SDK's integration test
 * checks what the host saw); prints "TOOL: ok|error: first line" per call.
 *
 * Exit: 0 ok, 1 the tool or JSON-RPC refused, 2 usage, 3 the host refused
 * or closed (code and reason on stderr), 4 any other failure. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

#include "jonggrang.h"
#include "posix_transport.h"

static uint8_t rx[4096 + 2];
static uint8_t tx[1024 + 2];
static char line[16384];

static int usage(void)
{
    fprintf(stderr,
            "usage: jg-posix --addr HOST:PORT --host-id HEX [--key FILE] [--project P] COMMAND\n"
            "commands: id | pair CODE [NAME] | status | tasks [STATUS] | reviews |\n"
            "          approve TASK | approve-oldest | reject TASK REASON |\n"
            "          events [CURSOR] | call TOOL [ARGS_JSON] | tour\n");
    return 2;
}

/* The device seed: 64 hex digits in the key file, created on first use. */
static int load_seed(const char *path, uint8_t seed[32])
{
    char hex[80];
    FILE *f = fopen(path, "r");
    if (f) {
        size_t n = fread(hex, 1, sizeof hex - 1, f);
        fclose(f);
        hex[n] = 0;
        hex[strcspn(hex, "\r\n")] = 0;
        return jg_hex_decode(hex, seed, 32) == JG_OK ? 0 : -1;
    }
    if (posix_random(NULL, seed, 32) != 0) {
        return -1;
    }
    f = fopen(path, "w");
    if (!f) {
        return -1;
    }
    chmod(path, 0600);
    jg_hex_encode(seed, 32, hex);
    fprintf(f, "%s\n", hex);
    fclose(f);
    return 0;
}

static int fail(jg_client *c, const char *what, int err, const char *text)
{
    if (err == JG_EREFUSED || err == JG_ECLOSED) {
        fprintf(stderr, "%s: refused (%u): %s\n", what, (unsigned)c->close_code, c->close_reason);
        return 3;
    }
    if (err == JG_ETOOL || err == JG_ERPC) {
        fprintf(stderr, "%s: %s: %s\n", what, jg_strerror(err), text ? text : "");
        return 1;
    }
    fprintf(stderr, "%s: %s\n", what, jg_strerror(err));
    return 4;
}

/* The id of the first task in a task_list answer (an array of tasks, or an
 * object with "tasks"). */
static int first_task(const char *text, size_t len, char *id, size_t cap)
{
    jg_span v;
    if (!jg_json_get(text, len, "0.id", &v) && !jg_json_get(text, len, "tasks.0.id", &v)) {
        return -1;
    }
    return jg_json_str(v, id, cap) > 0 ? 0 : -1;
}

static void show(const char *tool, int r, const char *text)
{
    size_t n = strcspn(text, "\n");
    printf("%s: %s: %.*s\n", tool, r == JG_OK ? "ok" : jg_strerror(r), (int)(n > 160 ? 160 : n),
           text);
}

/* One call per group of the operator API, with the generated wrappers. */
static void tour(jg_client *c, const char *project)
{
    static const char *const paths[] = {"src/login/**", NULL};
    static const char *const keys[] = {"ctrl+c", NULL};
    static const char *const kinds[] = {"task", NULL};
    const char *text = "";
    size_t len;
    int r;

    r = jg_op_projects_list(c, &text, &len);
    show("projects_list", r, text);
    {
        jg_session_move_args a = {0};
        a.target = "work";
        r = jg_op_session_move(c, &a, &text, &len);
        show("session_move", r, text);
    }
    {
        jg_team_status_args a = {0};
        a.project = project;
        r = jg_op_team_status(c, &a, &text, &len);
        show("team_status", r, text);
    }
    {
        jg_task_add_args a = {0};
        a.title = "Login form";
        a.id = "login-form";
        a.paths = paths;
        a.project = project;
        r = jg_op_task_add(c, &a, &text, &len);
        show("task_add", r, text);
    }
    {
        jg_agent_prompt_args a = {0};
        a.agent = "worker-1";
        a.text = "run the tests";
        a.wait = 5;
        a.project = project;
        r = jg_op_agent_prompt(c, &a, &text, &len);
        show("agent_prompt", r, text);
    }
    {
        jg_review_approve_args a = {0};
        a.task = "login-form";
        a.note = "ok";
        a.project = project;
        r = jg_op_review_approve(c, &a, &text, &len);
        show("review_approve", r, text);
    }
    {
        jg_memory_search_args a = {0};
        a.query = "login";
        a.limit = 3;
        a.project = project;
        r = jg_op_memory_search(c, &a, &text, &len);
        show("memory_search", r, text);
    }
    {
        jg_team_set_args a = {0};
        a.workers = 0;
        a.has_workers = 1;
        a.project = project;
        r = jg_op_team_set(c, &a, &text, &len);
        show("team_set", r, text);
    }
    {
        jg_pane_keys_args a = {0};
        a.keys = keys;
        a.pane = "w1:p1";
        r = jg_op_pane_keys(c, &a, &text, &len);
        show("pane_keys", r, text);
    }
    {
        jg_layout_args a = {0};
        a.preset = "grid";
        a.tab = "w1:t1";
        a.save = JG_FALSE;
        r = jg_op_layout(c, &a, &text, &len);
        show("layout", r, text);
    }
    {
        jg_events_wait_args a = {0};
        a.kinds = kinds;
        a.timeout = 1;
        a.project = project;
        r = jg_op_events_wait(c, &a, &text, &len);
        show("events_wait", r, text);
    }
    {
        jg_files_read_args a = {0};
        a.path = "README.md";
        a.max_bytes = 100;
        a.project = project;
        r = jg_op_files_read(c, &a, &text, &len);
        show("files_read", r, text);
    }
    {
        jg_candi_call_args a = {0};
        a.method = "pane.list";
        a.params_json = "{\"workspace\":\"w1\"}";
        r = jg_op_candi_call(c, &a, &text, &len);
        show("candi_call", r, text);
    }
}

int main(int argc, char **argv)
{
    const char *addr = NULL, *host_hex = NULL, *key = "jg-device.key", *project = NULL;
    const char *cmd, *text = "";
    char host[256], idhex[65];
    uint8_t seed[32], host_id[32];
    unsigned long port = JG_LITE_PORT;
    size_t len = 0;
    jg_transport io;
    posix_socket sock;
    jg_client c;
    int i, r;

    for (i = 1; i < argc && strncmp(argv[i], "--", 2) == 0; i += 2) {
        if (i + 1 >= argc) {
            return usage();
        }
        if (strcmp(argv[i], "--addr") == 0) {
            addr = argv[i + 1];
        } else if (strcmp(argv[i], "--host-id") == 0) {
            host_hex = argv[i + 1];
        } else if (strcmp(argv[i], "--key") == 0) {
            key = argv[i + 1];
        } else if (strcmp(argv[i], "--project") == 0) {
            project = argv[i + 1];
        } else {
            return usage();
        }
    }
    if (i >= argc) {
        return usage();
    }
    cmd = argv[i++];
    if (load_seed(key, seed) != 0) {
        fprintf(stderr, "cannot read or create the key file %s\n", key);
        return 4;
    }
    if (strcmp(cmd, "id") == 0) {
        uint8_t id[32];
        jg_device_id(seed, id);
        jg_hex_encode(id, 32, idhex);
        printf("%s\n", idhex);
        return 0;
    }
    if (!addr || !host_hex || jg_hex_decode(host_hex, host_id, 32) != JG_OK) {
        return usage();
    }
    {
        const char *colon = strrchr(addr, ':');
        size_t hl = colon ? (size_t)(colon - addr) : strlen(addr);
        if (hl == 0 || hl >= sizeof host) {
            return usage();
        }
        memcpy(host, addr, hl);
        host[hl] = 0;
        if (colon) {
            port = strtoul(colon + 1, NULL, 10);
        }
        if (port == 0 || port > 65535) {
            return usage();
        }
    }

    posix_transport(&io, &sock);
    r = jg_client_init(&c, &io, posix_random, NULL, seed, host_id, rx, sizeof rx, tx, sizeof tx,
                       line, sizeof line);
    if (r != JG_OK) {
        return fail(&c, "init", r, NULL);
    }

    if (strcmp(cmd, "pair") == 0) {
        char mode[16];
        uint64_t expires;
        if (i >= argc) {
            return usage();
        }
        r = jg_pair(&c, host, (uint16_t)port, argv[i], i + 1 < argc ? argv[i + 1] : "jg-posix",
                    mode, sizeof mode, &expires);
        if (r != JG_OK) {
            return fail(&c, "pair", r, NULL);
        }
        jg_hex_encode(c.device_id, 32, idhex);
        printf("paired mode=%s expires=%llu device=%s\n", mode, (unsigned long long)expires,
               idhex);
        return 0;
    }

    r = jg_operator_open(&c, host, (uint16_t)port, "jg-posix");
    if (r != JG_OK) {
        return fail(&c, "connect", r, NULL);
    }
    if (strcmp(cmd, "tour") == 0) {
        tour(&c, project);
        jg_close(&c);
        return 0;
    }
    if (strcmp(cmd, "status") == 0) {
        r = jg_team_status(&c, project, &text, &len);
    } else if (strcmp(cmd, "tasks") == 0) {
        r = jg_task_list(&c, project, i < argc ? argv[i] : NULL, &text, &len);
    } else if (strcmp(cmd, "reviews") == 0) {
        r = jg_reviews(&c, project, &text, &len);
    } else if (strcmp(cmd, "approve") == 0 && i < argc) {
        r = jg_review_approve(&c, project, argv[i], NULL, &text, &len);
    } else if (strcmp(cmd, "approve-oldest") == 0) {
        char id[128];
        r = jg_reviews(&c, project, &text, &len);
        if (r == JG_OK) {
            if (first_task(text, len, id, sizeof id) != 0) {
                printf("no task waits for approval\n");
                jg_close(&c);
                return 0;
            }
            r = jg_review_approve(&c, project, id, "approved from jg-posix", &text, &len);
        }
    } else if (strcmp(cmd, "reject") == 0 && i + 1 < argc) {
        r = jg_review_reject(&c, project, argv[i], argv[i + 1], &text, &len);
    } else if (strcmp(cmd, "events") == 0) {
        r = jg_events_wait(&c, project, i < argc ? argv[i] : NULL, 5, &text, &len);
    } else if (strcmp(cmd, "call") == 0 && i < argc) {
        r = jg_call(&c, argv[i], i + 1 < argc ? argv[i + 1] : NULL, &text, &len);
    } else {
        jg_close(&c);
        return usage();
    }
    if (r != JG_OK) {
        int code = fail(&c, cmd, r, text);
        jg_close(&c);
        return code;
    }
    printf("%s\n", text);
    jg_close(&c);
    return 0;
}
