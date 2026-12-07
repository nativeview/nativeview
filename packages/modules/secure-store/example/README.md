# `nativeview-secure-store` Standalone Showcase

Interactive pure-spec Desktop Skia showcase exercising `DirectSecureStoreClient`
(`NV_MOD_SECURE_STORE_SERVICE_ID = 0x0012`), `SecureStoreRules` key validation, and
`MemorySecureStore` over Direct-FFI without touching your OS Keychain.

## Run

```bash
# Headless CPU-Skia smoke verification
cargo run --manifest-path packages/modules/secure-store/example/Cargo.toml -- --headless-smoke

# Render a PNG screenshot
cargo run --manifest-path packages/modules/secure-store/example/Cargo.toml -- --screenshot /tmp/secure-store.png

# Launch interactive desktop Skia window
cargo run --manifest-path packages/modules/secure-store/example/Cargo.toml
```

## Test

```bash
cargo test --manifest-path packages/modules/secure-store/example/Cargo.toml
```
