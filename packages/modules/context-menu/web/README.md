<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-context-menu-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-context-menu-web.svg)](https://crates.io/crates/nativeview-context-menu-web)
[![docs.rs](https://docs.rs/nativeview-context-menu-web/badge.svg)](https://docs.rs/nativeview-context-menu-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-context-menu-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/context-menu/web)

Web DOM & SSR adapter for `nativeview-context-menu` (`WebTableSystem`).

Attaches declaratively to any live host view node without altering its element tag or
children:
- Emits `data-nv-context-menu=""`, `aria-haspopup="menu"`, `data-nv-context-menu-disabled`,
  and fallback `aria-label` in both SSR and live DOM commits.
- On `wasm32`, installs root `contextmenu` + touch long-press (`CONTEXT_MENU_LONG_PRESS_MS`)
  listeners and renders a top-layer `popover="manual"` `role="menu"` surface with roving focus,
  nested submenus, tri-state `menuitemcheckbox`, `data-destructive`, viewport-clamped `(x, y)`
  positioning, and live `ContextMenuDeferred` updates.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
