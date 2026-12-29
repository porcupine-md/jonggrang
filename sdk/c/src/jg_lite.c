/* jonggrang C SDK: lite handshake and records (MIT). See jg_lite.h. */
#include <string.h>

#include "jg_crypto.h"
#include "jg_lite.h"

static const char PROTOCOL_NAME[32] = {'N', 'o', 'i', 's', 'e', '_', 'I', 'K', '_', '2', '5',
                                       '5', '1', '9', '_', 'C', 'h', 'a', 'C', 'h', 'a', 'P',
                                       'o', 'l', 'y', '_', 'S', 'H', 'A', '2', '5', '6'};
static const char PROLOGUE[] = "jonggrang-lite/1";

/* --- keys --- */

void jg_lite_x25519_secret(uint8_t out[32], const uint8_t seed[32])
{
    uint8_t h[64];
    jg_sha512(h, seed, 32);
    memcpy(out, h, 32);
    jg_wipe(h, sizeof h);
    out[0] &= 248;
    out[31] &= 127;
    out[31] |= 64;
}

void jg_lite_ed25519_public(uint8_t out[32], const uint8_t seed[32])
{
    uint8_t s[32];
    jg_lite_x25519_secret(s, seed);
    jg_ed25519_base(out, s);
    jg_wipe(s, sizeof s);
}

static int is_zero(const uint8_t *b, size_t n)
{
    uint8_t acc = 0;
    size_t i;
    for (i = 0; i < n; i++) {
        acc |= b[i];
    }
    return acc == 0;
}

static int dh(uint8_t out[32], const uint8_t sk[32], const uint8_t pk[32])
{
    jg_x25519(out, sk, pk);
    return is_zero(out, 32) ? JG_EKEY : JG_OK;
}

/* --- symmetric state --- */

static void hmac(uint8_t out[32], const uint8_t key[32], const uint8_t *a, size_t an,
                 const uint8_t *b, size_t bn)
{
    uint8_t pad[64];
    uint8_t inner[32];
    jg_sha256_ctx c;
    int i;
    memset(pad, 0x36, 64);
    for (i = 0; i < 32; i++) {
        pad[i] ^= key[i];
    }
    jg_sha256_init(&c);
    jg_sha256_update(&c, pad, 64);
    jg_sha256_update(&c, a, an);
    if (bn) {
        jg_sha256_update(&c, b, bn);
    }
    jg_sha256_final(&c, inner);
    memset(pad, 0x5c, 64);
    for (i = 0; i < 32; i++) {
        pad[i] ^= key[i];
    }
    jg_sha256_init(&c);
    jg_sha256_update(&c, pad, 64);
    jg_sha256_update(&c, inner, 32);
    jg_sha256_final(&c, out);
    jg_wipe(pad, sizeof pad);
    jg_wipe(inner, sizeof inner);
}

/* Noise HKDF with two outputs. */
static void hkdf2(const uint8_t ck[32], const uint8_t *ikm, size_t n, uint8_t o1[32],
                  uint8_t o2[32])
{
    static const uint8_t one = 1, two = 2;
    uint8_t temp[32], t1[32];
    hmac(temp, ck, ikm, n, NULL, 0);
    hmac(t1, temp, &one, 1, NULL, 0);
    hmac(o2, temp, t1, 32, &two, 1);
    memcpy(o1, t1, 32);
    jg_wipe(temp, sizeof temp);
    jg_wipe(t1, sizeof t1);
}

static void mix_hash(jg_lite_sym *s, const uint8_t *data, size_t n)
{
    jg_sha256_ctx c;
    jg_sha256_init(&c);
    jg_sha256_update(&c, s->h, 32);
    jg_sha256_update(&c, data, n);
    jg_sha256_final(&c, s->h);
}

static void mix_key(jg_lite_sym *s, uint8_t ikm[32])
{
    uint8_t ck[32];
    hkdf2(s->ck, ikm, 32, ck, s->k);
    memcpy(s->ck, ck, 32);
    jg_wipe(ck, sizeof ck);
    jg_wipe(ikm, 32);
    s->n = 0;
    s->has_key = 1;
}

/* buf holds n plaintext bytes; afterwards n + 16 ciphertext bytes. */
static void encrypt_and_hash(jg_lite_sym *s, uint8_t *buf, size_t n)
{
    jg_aead_seal(s->k, s->n++, s->h, 32, buf, n, buf + n);
    mix_hash(s, buf, n + JG_LITE_TAG);
}

/* buf holds n ciphertext bytes (tag included); plaintext n - 16 after. */
static int decrypt_and_hash(jg_lite_sym *s, uint8_t *buf, size_t n)
{
    uint8_t h[32];
    if (n < JG_LITE_TAG) {
        return JG_EPROTO;
    }
    memcpy(h, s->h, 32);
    mix_hash(s, buf, n); /* the hash covers the ciphertext */
    if (jg_aead_open(s->k, s->n, h, 32, buf, n - JG_LITE_TAG, buf + n - JG_LITE_TAG) != 0) {
        return JG_EDECRYPT;
    }
    s->n++;
    return JG_OK;
}

/* --- handshake --- */

int jg_lite_begin(jg_lite_hs *hs, const uint8_t seed[32], const uint8_t host_id[32],
                  const uint8_t ephemeral[32])
{
    memset(hs, 0, sizeof *hs);
    jg_ed25519_to_x25519(hs->rs, host_id);
    if (is_zero(hs->rs, 32)) {
        return JG_EKEY;
    }
    memcpy(hs->sym.h, PROTOCOL_NAME, 32);
    memcpy(hs->sym.ck, PROTOCOL_NAME, 32);
    mix_hash(&hs->sym, (const uint8_t *)PROLOGUE, sizeof PROLOGUE - 1);
    mix_hash(&hs->sym, hs->rs, 32);
    jg_lite_x25519_secret(hs->s, seed);
    jg_ed25519_base(hs->device_id, hs->s);
    memcpy(hs->e, ephemeral, 32);
    hs->max_record = JG_LITE_MIN_RECORD;
    return JG_OK;
}

int jg_lite_hello(jg_lite_hs *hs, const char *alpn, uint16_t max_record, uint8_t *out,
                  size_t cap, size_t *out_len)
{
    size_t alpn_len = strlen(alpn);
    size_t payload = 36 + alpn_len;
    size_t need = JG_LITE_HELLO_OVERHEAD + payload;
    uint8_t ikm[32];
    uint8_t *p;
    int r;
    if (alpn_len > 255 || max_record < JG_LITE_MIN_RECORD) {
        return JG_EARG;
    }
    if (cap < need) {
        return JG_ETOOBIG;
    }
    hs->max_record = max_record;
    /* e */
    jg_x25519_base(out, hs->e);
    mix_hash(&hs->sym, out, 32);
    /* es */
    if ((r = dh(ikm, hs->e, hs->rs)) != JG_OK) {
        return r;
    }
    mix_key(&hs->sym, ikm);
    /* s */
    p = out + 32;
    jg_x25519_base(p, hs->s);
    encrypt_and_hash(&hs->sym, p, 32);
    /* ss */
    if ((r = dh(ikm, hs->s, hs->rs)) != JG_OK) {
        return r;
    }
    mix_key(&hs->sym, ikm);
    /* the Hello */
    p = out + 32 + 32 + JG_LITE_TAG;
    p[0] = 1;
    memcpy(p + 1, hs->device_id, 32);
    p[33] = (uint8_t)(max_record >> 8);
    p[34] = (uint8_t)max_record;
    p[35] = (uint8_t)alpn_len;
    memcpy(p + 36, alpn, alpn_len);
    encrypt_and_hash(&hs->sym, p, payload);
    *out_len = need;
    return JG_OK;
}

int jg_lite_finish(jg_lite_hs *hs, uint8_t *msg, size_t len, jg_lite_transport *t,
                   uint32_t *code, const char **reason, size_t *reason_len)
{
    uint8_t ikm[32];
    uint8_t *pl;
    size_t pl_len;
    uint32_t c;
    uint16_t peer_max;
    int r;
    *code = 0;
    *reason = "";
    *reason_len = 0;
    if (len < JG_LITE_REPLY_OVERHEAD + 6) {
        r = JG_EPROTO;
        goto out;
    }
    mix_hash(&hs->sym, msg, 32); /* e */
    if ((r = dh(ikm, hs->e, msg)) != JG_OK) { /* ee */
        goto out;
    }
    mix_key(&hs->sym, ikm);
    if ((r = dh(ikm, hs->s, msg)) != JG_OK) { /* se */
        goto out;
    }
    mix_key(&hs->sym, ikm);
    pl = msg + 32;
    pl_len = len - 32;
    if ((r = decrypt_and_hash(&hs->sym, pl, pl_len)) != JG_OK) {
        goto out;
    }
    pl_len -= JG_LITE_TAG;
    c = ((uint32_t)pl[0] << 24) | ((uint32_t)pl[1] << 16) | ((uint32_t)pl[2] << 8) | pl[3];
    peer_max = (uint16_t)((pl[4] << 8) | pl[5]);
    if (c != 0) {
        *code = c;
        *reason = (const char *)pl + 6;
        *reason_len = pl_len - 6;
        r = JG_EREFUSED;
        goto out;
    }
    if (peer_max < JG_LITE_MIN_RECORD) {
        r = JG_EPROTO;
        goto out;
    }
    /* Split: the initiator sends with the first key. */
    memset(t, 0, sizeof *t);
    hkdf2(hs->sym.ck, NULL, 0, t->k_send, t->k_recv);
    t->send_max = peer_max;
    t->recv_max = hs->max_record;
    memcpy(t->hash, hs->sym.h, 32);
    r = JG_OK;
out:
    jg_wipe(ikm, sizeof ikm);
    jg_wipe(hs, sizeof *hs);
    return r;
}

/* --- records --- */

size_t jg_lite_max_data(const jg_lite_transport *t)
{
    return (size_t)t->send_max - JG_LITE_TAG - 1;
}

int jg_lite_seal(jg_lite_transport *t, uint8_t type, const uint8_t *head, size_t head_len,
                 const uint8_t *body, size_t body_len, uint8_t *out, size_t cap,
                 size_t *out_len)
{
    size_t pt = 1 + head_len + body_len;
    size_t len = pt + JG_LITE_TAG;
    if (len > t->send_max) {
        return JG_ETOOBIG;
    }
    if (2 + len > cap) {
        return JG_ETOOBIG;
    }
    if (t->n_send == UINT64_MAX) {
        return JG_EPROTO;
    }
    out[0] = (uint8_t)(len >> 8);
    out[1] = (uint8_t)len;
    out[2] = type;
    if (head_len) {
        memcpy(out + 3, head, head_len);
    }
    if (body_len) {
        memmove(out + 3 + head_len, body, body_len);
    }
    jg_aead_seal(t->k_send, t->n_send++, NULL, 0, out + 2, pt, out + 2 + pt);
    *out_len = 2 + len;
    return JG_OK;
}

int jg_lite_open(jg_lite_transport *t, uint8_t *msg, size_t len, uint8_t *type,
                 uint8_t **body, size_t *body_len)
{
    size_t pt;
    if (len > t->recv_max) {
        return JG_ETOOBIG;
    }
    if (len < 1 + JG_LITE_TAG) {
        return JG_EPROTO;
    }
    if (t->n_recv == UINT64_MAX) {
        return JG_EPROTO;
    }
    pt = len - JG_LITE_TAG;
    if (jg_aead_open(t->k_recv, t->n_recv, NULL, 0, msg, pt, msg + pt) != 0) {
        return JG_EDECRYPT;
    }
    t->n_recv++;
    *type = msg[0];
    *body = msg + 1;
    *body_len = pt - 1;
    if (*type == JG_LITE_RECORD_CLOSE && *body_len < 4) {
        return JG_EPROTO;
    }
    if (*type != JG_LITE_RECORD_DATA && *type != JG_LITE_RECORD_CLOSE) {
        return JG_EPROTO;
    }
    return JG_OK;
}
