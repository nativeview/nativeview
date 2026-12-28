<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-websocket`

[![crates.io](https://img.shields.io/crates/v/nativeview-websocket.svg)](https://crates.io/crates/nativeview-websocket)
[![docs.rs](https://docs.rs/nativeview-websocket/badge.svg)](https://docs.rs/nativeview-websocket)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/websocket) · [API Reference](https://docs.rs/nativeview-websocket) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/websocket)

Use this module to talk to an application server over `ws` or `wss`. The client sends ordinary WebSocket messages, with no NativeView handshake.

Start `Client::connect(Options::new(url))` on a Tokio runtime. Wait for `Event::Opened` before sending. Use `text` with a String or `binary` with owned Bytes. Each incoming event contains a complete message, including messages sent across multiple frames. The native client transfers the binary buffer to the caller, which can return it to the writer.

Set `authorization` or `origin` on the options to supply handshake headers on native platforms. Use TLS for credentials. On the Rust client, all resolved addresses must be public unless you explicitly enable `allow_loopback` for a local development server. Browsers own both headers and reject these overrides. The `nativeview-websocket-web` service uses the page's WebSocket API and receives binary data as ArrayBuffers.

Set `retry` to opt into a finite number of retries after abnormal disconnects. The delay doubles up to `limit_ms` and is randomized between half and all of the current limit. A peer close ends the connection. Closing during a delay cancels further attempts. Messages are never replayed on another connection.

Use close code 1000 or a code from 3000 through 4999. Close reasons can contain up to 123 UTF-8 bytes.

The generated `WebSocketHybrid` service provides handles and events. Apple and Android also expose a standalone `Connection` for URLSession and OkHttp. Companion guests cannot open raw sockets.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
