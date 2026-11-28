# `nve-wire-core`

Sans-I/O binary wire framing (`NveWireFrame` v2), Bearer-token handshake, URI parser, and client session state machine (`packages/core/wire-core`, **Core Wire layer**).

## Key Public API

- `frame::{NveWireFrame, NveWireFrameRef, NveWireHeader, NveWireChannel, NveWireKind, NveWireError}`, `handshake`, `session`
- `uri`, `NveCommandBatch`, `NveEventBatch`

```rust
use nve_wire_core::{NveWireFrame, NveWireKind};

let frame = NveWireFrame::new(NveWireKind::CommandDelta, 1, b"delta".to_vec());
let bytes = frame.encode().unwrap();
assert!(!bytes.is_empty());
```

## Dependency Invariants

- **Depends on**: `nve-abi` (zero async runtime, TLS, or socket crates — `wasm32`-ready).
- **Must NOT depend on**: `tokio`, `quinn`, `dioxus*`, `web-sys`, `skia-safe`, `serde_json`, `packages/modules/*`, or `hosts/*`.

## Verification

```bash
cargo test -p nve-wire-core
```
