# `nativeview-wire-core`

Sans-I/O binary wire framing (`NvWireFrame` v2), Bearer-token handshake, URI parser, and client session state machine (`packages/core/wire-core`, **Core Wire layer**).

## Key Public API

- `frame::{NvWireFrame, NvWireFrameRef, NvWireHeader, NvWireChannel, NvWireKind, NvWireError}`, `handshake`, `session`
- `uri`, `NvCommandBatch`, `NvEventBatch`

```rust
use nativeview_wire_core::{NvWireFrame, NvWireKind};

let frame = NvWireFrame::new(NvWireKind::CommandDelta, 1, b"delta".to_vec());
let bytes = frame.encode().unwrap();
assert!(!bytes.is_empty());
```

## Dependency Invariants

- **Depends on**: `nativeview-abi` (zero async runtime, TLS, or socket crates — `wasm32`-ready).
- **Must NOT depend on**: `tokio`, `quinn`, `dioxus*`, `web-sys`, `skia-safe`, `serde_json`, `packages/modules/*`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-wire-core
```
