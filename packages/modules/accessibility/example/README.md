# NativeView Accessibility Showcase (`packages/modules/accessibility/example`)

Standalone pure-spec Desktop Skia showcase for `nativeview-accessibility` (`AccessKitTreeBridge`, incremental `ChangeSet` diffing, `TableSemantics`, and epoch-guarded `ActionRequest` translation).

## Run

```bash
cargo run --manifest-path packages/modules/accessibility/example/Cargo.toml
cargo run --manifest-path packages/modules/accessibility/example/Cargo.toml -- --headless-smoke
cargo test --manifest-path packages/modules/accessibility/example/Cargo.toml
```
