<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-router`

[![crates.io](https://img.shields.io/crates/v/nativeview-router.svg)](https://crates.io/crates/nativeview-router)
[![docs.rs](https://docs.rs/nativeview-router/badge.svg)](https://docs.rs/nativeview-router)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/router) · [API Reference](https://docs.rs/nativeview-router) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/router)

Type-safe stack, tab, modal, and deep-link router for Native View Engine.

`nativeview-router` provides zero-VDOM reactive routing (`RouterProvider`, `Tabs`, `Outlet`,
`ModalHost`, `Link`), synchronous cycle-checked [`NavigationGuard`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=NavigationGuard)s, RFC 3986 [`QueryParams`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=QueryParams),
custom-scheme & universal [`DeepLinkConfig`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=DeepLinkConfig) matching, Browser History API synchronization
([`WebHistoryAdapter`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=WebHistoryAdapter)), and a compact binary navigation wire protocol ([`NavPacket`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=NavPacket)) bridged
over `nativeview-interop::NvChannelBus`. Re-exported from the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate as `nativeview::router`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/arch-overview-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/arch-overview-light.svg">
  <img alt="Native View Router Architecture" src="https://nativeview.org/assets/docs/arch-overview-light.svg">
</picture>

## Quick Start

Add `nativeview-router` directly or use the default `router` feature on `nativeview`:

```toml
[dependencies]
nativeview-router = "0.1"
```

Define typed routes with [`define_routes!`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=define_routes), parse URIs with typed path and query parameters,
and drive history + modal stacks with [`RouterState`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=RouterState):

```rust
use nativeview_router::{RouterState, Routable, define_routes};

define_routes! {
    pub enum AppRoute {
        #[route("/", title = "Home")]
        Home,
        #[route("/issues/:id", title = "Issue")]
        Issue {
            id: u64,
            #[query]
            tab: Option<String>,
        },
        #[route("/docs/*slug", title = "Docs")]
        Docs { slug: String },
    }
}

let parsed = AppRoute::parse_uri("/issues/42?tab=comments").expect("valid route");
assert_eq!(parsed, AppRoute::Issue { id: 42, tab: Some("comments".into()) });
assert_eq!(parsed.to_path(), "/issues/42?tab=comments");

let mut router = RouterState::new(AppRoute::Home);
router.push(parsed)?;
assert!(router.can_go_back());
router.pop()?;
assert_eq!(router.current_route(), &AppRoute::Home);
```

## Architecture & Key Modules

- **Typed Routes** ([`route`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=route), [`define_routes!`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=define_routes)): zero-proc-macro [`Routable`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=Routable) enums with
  `:param`, `*wildcard`, `#[query]`, and `#[fragment]` capture plus [`normalize_path`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=normalize_path).
- **History & Tab Stacks** ([`stack`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=stack), [`tabs`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=tabs)): [`RouterState`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=RouterState) (cursor history + isolated
  modal stack) and [`TabRouterState`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=TabRouterState) (independent per-tab back-stacks + shared modals).
- **Reactive View Integration** ([`view_ui`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=view_ui)): [`RouterProvider`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=RouterProvider), [`Tabs`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=Tabs), [`Outlet`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=Outlet),
  [`ModalHost`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=ModalHost), [`Link`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=Link), [`Navigator`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=Navigator), and hooks ([`use_router`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=use_router), [`use_route`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=use_route),
  [`use_params`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=use_params), [`use_active_modal`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=use_active_modal)).
- **Drawers & Tab Pagers** ([`DrawerNavigator`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=DrawerNavigator), [`TopTabNavigator`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=TopTabNavigator)): containers that follow a
  finger, pen, or mouse. A swipe may start on a card or link; a control that captures the
  pointer keeps its drag. Closing a drawer returns the focus to the control that had it when
  the drawer opened. A control that a `Show` or `Match` builds later takes part with
  `.with(drawer.focus_source())` ([`DrawerController::focus_source`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=DrawerController%3A%3Afocus_source)).
- **State in the Address** ([`use_url_state`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=use_url_state), [`Outlet::nested`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=Outlet%3A%3Anested), [`use_leave_guard`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=use_leave_guard)): the
  path identifies a view, query and fragment are its state. Changing state updates its readers
  and builds nothing; Back restores views, state, and scroll offsets.
- **Navigation Guards** ([`guard`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=guard)): synchronous [`NavigationGuard`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=NavigationGuard) / [`GuardChain`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=GuardChain) with
  automatic redirect-cycle and hop-limit protection.
- **Deep Links & Host Drain** ([`deeplink`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=deeplink), [`drain`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=drain)): [`DeepLinkConfig`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=DeepLinkConfig) matching
  custom schemes, HTTPS universal links, and web paths plus bounded draining of pending URLs
  and notification taps ([`NotificationDeepLinkMatch`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=NotificationDeepLinkMatch)).
- **Web History & Channel Bridge** ([`web`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=web), [`channel`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=channel), [`nav_codec`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=nav_codec)): [`WebHistoryAdapter`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=WebHistoryAdapter)
  (`MemoryHistoryBackend` + `wasm32` `BrowserHistoryBackend`) and [`RouterChannelBridge`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=RouterChannelBridge) for
  cross-surface binary [`NavPacket`](https://docs.rs/nativeview-router/latest/nativeview_router/?search=NavPacket) sync.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
