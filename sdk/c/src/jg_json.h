/* jonggrang C SDK: a minimal JSON writer and reader (MIT). No malloc, no
 * recursion: the writer appends to a caller buffer, the reader walks spans
 * of the input text. Enough for JSON-RPC envelopes and tool results. */
#ifndef JG_JSON_H
#define JG_JSON_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* --- writer --- */

typedef struct {
    char *buf;
    size_t cap;
    size_t len;
    int overflow;   /* set when something did not fit */
    int need_comma; /* inside an object or array, after the first item */
} jg_jw;

void jg_jw_init(jg_jw *w, char *buf, size_t cap);
void jg_jw_raw(jg_jw *w, const char *text);    /* appends text as is */
void jg_jw_open(jg_jw *w, char bracket);       /* '{' or '[' */
void jg_jw_close(jg_jw *w, char bracket);      /* '}' or ']' */
void jg_jw_key(jg_jw *w, const char *key);     /* "key": (in an object) */
void jg_jw_str(jg_jw *w, const char *s);       /* an escaped string value */
void jg_jw_int(jg_jw *w, long long v);
void jg_jw_bool(jg_jw *w, int v);
/* Convenience: "key": "value" / "key": n (a NULL string value is skipped). */
void jg_jw_kstr(jg_jw *w, const char *key, const char *s);
void jg_jw_kint(jg_jw *w, const char *key, long long v);
/* NUL-terminates; JG_OK or JG_ETOOBIG (values in jg_lite.h). */
int jg_jw_finish(jg_jw *w);

/* --- reader --- */

typedef struct {
    const char *p; /* first byte of the value */
    size_t n;      /* its length (strings include their quotes) */
} jg_span;

/* Finds the value at path in the JSON text: keys separated by '.', a
 * number selects an array element ("result.content.0.text"); "" is the
 * whole value. Returns 1 when found. */
int jg_json_get(const char *js, size_t len, const char *path, jg_span *out);
/* 's' string, 'n' number, 'o' object, 'a' array, 't' true, 'f' false,
 * 'z' null, 0 for an empty or invalid span. */
char jg_json_type(jg_span v);
/* Unescapes a string value into out (NUL-terminated, \uXXXX as UTF-8).
 * Returns the length, or JG_ETOOBIG / JG_EPROTO. out may equal v.p (in
 * place: the result is never longer than the input). */
int jg_json_str(jg_span v, char *out, size_t cap);
int jg_json_int(jg_span v, long long *out);  /* 1 when v is an integer */
int jg_json_bool(jg_span v, int *out);       /* 1 when v is true or false */
/* Iterates an array: start with *pos = 0; returns 1 and the next element
 * while there is one. */
int jg_json_next(jg_span arr, size_t *pos, jg_span *item);
/* 1 when the string value v equals s. */
int jg_json_eq(jg_span v, const char *s);

#ifdef __cplusplus
}
#endif

#endif
