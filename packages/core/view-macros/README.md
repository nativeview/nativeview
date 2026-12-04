# `nativeview-view-macros`

Thin proc-macro crate providing `view!`, `#[component]`, `#[derive(FlatState)]`, and `#[derive(ReactiveStore)]` on top of `nativeview-view-syntax`, `nativeview-reactive`, and `nativeview-view` (zero `dioxus-*` dependencies).

## Macros

- **`view! { ... }`**: 1:1 typed Rust builder sugar parsed by `nativeview-view-syntax`, emitting debug-only `AnchoredView` wrappers with `AnchorKey`s bit-exact identical to `nativeview-cli`'s `view_diff`, zero-alloc static strings, autoref-specialized reactive vs eager string interpolation, and reactive `if` / `if let` / `match` / `for ... key ...` lowering.
- **`#[component]`**: Transforms a component function into a lazy concrete `View` struct executing its single monomorphization-firewall `mount_body` inside a fresh child `ScopeId`, with positional `::new(...)` for required props, chainable setters for optional/children props, and a required-props typestate `::builder()`.
- **`#[derive(FlatState)]`**: Derives `nativeview_reactive::FlatState` (and `FlatStateOwned`) with deterministic `XXH64` `TYPE_TAG`s, fixed-width zero-header fast paths, variable-width bounds-checked field directories, and zero-copy `View<'a>` projections for structs and enums.
- **`#[derive(ReactiveStore)]`**: Derives `nativeview_reactive::ReactiveStore` + a `Copy` `<Name>Store` / `<Name>Handle` with per-field `StateSlab` slots, per-field `Trigger`s, `Copy` `FieldSignal<F>` accessors, `#[ephemeral]` `LocalSignal` fields skipped from snapshots, and `#[ephemeral(init = |view| ...)]` automatic cold-restore rehydration.
