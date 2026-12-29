# jonggrang-sdk-core

The `#![no_std]` + `alloc` core of jonggrang's client protocol 1: stream
kinds, frames, pairing messages, operator JSON-RPC types and the lite
transport's `Noise_IK_25519_ChaChaPoly_SHA256` handshake on the device's
ed25519 key. It is sans-I/O, so embedded devices (ESP32 and similar, where
iroh cannot run) can be jonggrang clients over any TCP stack.

The iroh SDK [`jonggrang-sdk`](https://docs.rs/jonggrang-sdk) and the host
use the same types. Docs: [SDKs](https://github.com/porcupine-md/jonggrang/blob/main/docs/sdk.md)
and [client protocol](https://github.com/porcupine-md/jonggrang/blob/main/docs/protocol.md).

```bash
cargo build -p jonggrang-sdk-core --target thumbv7em-none-eabihf
```

License: MIT.
