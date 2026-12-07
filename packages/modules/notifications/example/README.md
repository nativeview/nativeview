# `nativeview-notifications` Standalone Showcase Example

Interactive cross-platform showcase exercising `nativeview-notifications` Direct-FFI (`DirectNotificationsClient`) across Skia desktop (pure-spec `MemoryNotifications` via `OwnedHostOps<NvModNotificationsHostOps>`, keeping OS ObjC/C notification cores strictly in host shells) and Web (`WebNotifications` via `OwnedHostBridge` + `WebDirectState` + `WebHostDrainGuard`):

- Checking (`check_permission`) and requesting (`request_permission`) notification authorization,
- Posting normal, critical, silent, and multi-action (`action_labels`) notifications,
- Cancelling the last delivered notification (`cancel_notification`) or all notifications (`cancel_all`),
- Atomically draining and inspecting clicked, action-clicked, and dismissed events (`poll_events`).

## Run Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/notifications/example/Cargo.toml
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/notifications/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/notifications/example/Cargo.toml -- --screenshot /tmp/notifications-showcase.png
```

## Run Native Headless & Skia Tests

```bash
cargo test --manifest-path packages/modules/notifications/example/Cargo.toml
```

## Build Web Bundle

Run `cargo xtask codegen abi` first on a fresh checkout so generated policy files exist:

```bash
cargo xtask codegen abi
wasm-pack build packages/modules/notifications/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/notifications/example/web/` with any static HTTP server and open `index.html`.
