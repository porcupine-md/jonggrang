/* jonggrang C SDK: the lite transport's handshake and records, sans-I/O
 * (MIT). Noise_IK_25519_ChaChaPoly_SHA256 with the prologue
 * "jonggrang-lite/1" on the device's ed25519 key, byte for byte the same
 * as the Rust crate jonggrang-sdk-core (shared vectors in
 * tests/lite_vectors.txt). Spec: docs/protocol.md, "Lite transport".
 *
 * Most programs use jonggrang.h, which runs this over a transport. */
#ifndef JG_LITE_H
#define JG_LITE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define JG_LITE_TAG 16
#define JG_LITE_MIN_RECORD 1024
#define JG_LITE_HELLO_OVERHEAD (32 + 32 + 16 + 16)
#define JG_LITE_REPLY_OVERHEAD (32 + 16)
#define JG_LITE_RECORD_DATA 0
#define JG_LITE_RECORD_CLOSE 1

/* Return codes (shared with jonggrang.h). */
#define JG_OK 0
#define JG_EIO (-1)       /* the transport failed or the peer hung up */
#define JG_ETIMEOUT (-2)  /* nothing arrived in time */
#define JG_EPROTO (-3)    /* a message that does not parse */
#define JG_EDECRYPT (-4)  /* authentication failed: wrong keys or tampered bytes */
#define JG_EREFUSED (-5)  /* the host refused or closed: see close_code / close_reason */
#define JG_ETOOBIG (-6)   /* does not fit the buffer */
#define JG_EARG (-7)      /* bad argument */
#define JG_ERPC (-8)      /* a JSON-RPC error answer */
#define JG_ETOOL (-9)     /* the tool answered isError: true */
#define JG_ESTATE (-10)   /* not open, or already open */
#define JG_EKEY (-11)     /* invalid or low-order key */
#define JG_ECLOSED (-12)  /* the host closed normally (close code 0) */
#define JG_EIROH (-13)    /* an iroh pairing URI: needs an iroh client */

/* Symmetric Noise state. */
typedef struct {
    uint8_t ck[32];
    uint8_t h[32];
    uint8_t k[32];
    uint64_t n;
    int has_key;
} jg_lite_sym;

/* The device's handshake: about 270 bytes. */
typedef struct {
    jg_lite_sym sym;
    uint8_t s[32];         /* X25519 secret of the device seed */
    uint8_t rs[32];        /* the host's X25519 static */
    uint8_t e[32];         /* ephemeral secret */
    uint8_t device_id[32]; /* ed25519 public key */
    uint16_t max_record;
} jg_lite_hs;

/* An established channel: 108 bytes. */
typedef struct {
    uint8_t k_send[32];
    uint8_t k_recv[32];
    uint64_t n_send;
    uint64_t n_recv;
    uint16_t send_max; /* largest message the host accepts */
    uint16_t recv_max; /* largest message this side accepts */
    uint8_t hash[32];  /* the handshake hash */
} jg_lite_transport;

/* Keys. */
void jg_lite_x25519_secret(uint8_t out[32], const uint8_t seed[32]);
void jg_lite_ed25519_public(uint8_t out[32], const uint8_t seed[32]);

/* Starts a handshake from the device's ed25519 seed to host_id (the host's
 * ed25519 public key). ephemeral: 32 fresh random bytes, never reused. */
int jg_lite_begin(jg_lite_hs *hs, const uint8_t seed[32], const uint8_t host_id[32],
                  const uint8_t ephemeral[32]);

/* Writes the first message (-> e, es, s, ss with the Hello) to out, without
 * the length prefix. alpn: e.g. "jonggrang/operator/1". */
int jg_lite_hello(jg_lite_hs *hs, const char *alpn, uint16_t max_record, uint8_t *out,
                  size_t cap, size_t *out_len);

/* Reads the host's message (<- e, ee, se with the Reply), decrypting msg in
 * place. JG_OK fills t; JG_EREFUSED sets *code and the reason (pointing
 * into msg, not NUL-terminated). Wipes hs either way. */
int jg_lite_finish(jg_lite_hs *hs, uint8_t *msg, size_t len, jg_lite_transport *t,
                   uint32_t *code, const char **reason, size_t *reason_len);

/* Seals one record: out gets [len u16 BE][ciphertext + tag]. type: 0 data,
 * 1 close (head: the 4-byte code). */
int jg_lite_seal(jg_lite_transport *t, uint8_t type, const uint8_t *head, size_t head_len,
                 const uint8_t *body, size_t body_len, uint8_t *out, size_t cap,
                 size_t *out_len);

/* Opens one record (without its length prefix) in place: *type and the
 * body inside msg. */
int jg_lite_open(jg_lite_transport *t, uint8_t *msg, size_t len, uint8_t *type,
                 uint8_t **body, size_t *body_len);

/* The most stream bytes one record carries to the host. */
size_t jg_lite_max_data(const jg_lite_transport *t);

#ifdef __cplusplus
}
#endif

#endif
