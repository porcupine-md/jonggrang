# jonggrang C SDK

A jonggrang client in portable C99 for ESP32 (ESP-IDF, Arduino) and POSIX,
over the lite transport (`jonggrang tunnel up --lite` on the host). MIT;
the vendored Monocypher in `src/monocypher/` is CC0 or BSD-2.

Guide, footprint and ESP32 wiring: [docs/sdk.md: C SDK](../../docs/sdk.md#c-sdk-esp32-and-posix).
Wire format: [docs/protocol.md: Lite transport](../../docs/protocol.md#lite-transport-embedded-clients).

## Layout

| Path | What |
|---|---|
| `src/jonggrang.h` | the API: `jg_client`, `jg_transport`, pairing, operator calls |
| `src/jg_api.h` | `jg_op_<tool>()` for every operator tool, generated from `docs/api/jonggrang-api.json` (`make api`) |
| `src/jg_lite.h` | the sans-I/O Noise_IK handshake and records |
| `src/jg_json.h` | the minimal JSON writer and path reader |
| `src/jg_crypto.h` | the crypto interface (`-DJG_CRYPTO_CUSTOM` to replace Monocypher) |
| `examples/posix` | `jg-posix`, a command-line client |
| `examples/esp-idf` | ESP-IDF 5.x status display and approve button |
| `examples/arduino` | the same on the Arduino core |
| `tests/` | unit tests and the vectors shared with `jonggrang-sdk-core` |

## Build

```sh
make                 # build/libjonggrang.a and build/jg-posix
make test            # unit tests + jg-posix against a lite daemon (needs cargo)
make size            # footprint of the POSIX example
make api             # regenerate src/jg_api.[ch] after the API spec changes
```

Elsewhere, compile `src/*.c` and `src/monocypher/*.c` with `-Isrc`.
ESP-IDF: `examples/esp-idf/components/jonggrang` is a ready component.
Arduino: copy or link `sdk/c` into your libraries folder as `jonggrang`.

## Use

```c
jg_transport io = {&sock, my_connect, my_send, my_recv, my_close};
static uint8_t rx[2048 + 2], tx[1024 + 2];
static char line[6144];
jg_client c;
const char *text;
size_t len;

jg_client_init(&c, &io, my_random, NULL, seed, host_id, rx, sizeof rx, tx, sizeof tx,
               line, sizeof line);
jg_pair(&c, host, 7394, "ABCD-EFGH", "esp32", mode, sizeof mode, NULL); /* first boot */
if (jg_operator_open(&c, host, 7394, "esp32-status") == JG_OK) {
    if (jg_reviews(&c, NULL, &text, &len) == JG_OK)
        printf("%s\n", text);
    jg_close(&c);
}
```

- `seed`: the device's 32-byte ed25519 seed, from the hardware RNG once,
  kept in flash (NVS, Preferences). Its public key is the device id.
- `host_id`: the 64 hex digits `jonggrang tunnel pair --lite` prints
  (`jg_hex_decode`).
- Errors are negative `JG_E*` codes (`jg_strerror`). `JG_EREFUSED`: the
  host refused or closed the stream; `c.close_code` and `c.close_reason`
  say why (1 not paired, 2 revoked, 3 mode changed, 4 host stopped).
- Every operator tool: `jg_op_<tool>(&c, &args, &text, &len)` with a
  zeroed `jg_<tool>_args` (see `src/jg_api.h` and
  [docs/sdk.md: API coverage](../../docs/sdk.md#api-coverage)).
- Results point into the line buffer and stay valid until the next call.
- After `JG_EIO`, `JG_EDECRYPT` or `JG_EPROTO` the connection is closed:
  open it again.
