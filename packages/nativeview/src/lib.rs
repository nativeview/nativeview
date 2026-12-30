//! Cross-platform Rust UI engine driving **real platform-native views**, **Skia GPU canvases**,
//! and **Web WASM + Streaming SSR** from one zero-copy binary IR — with fine-grained push-pull
//! signals, an OKLCH accessible UI kit, typed CBOR RPC, and multiplayer CRDT sync.
//!
//! ![Native View Engine Architecture](https://nativeview.org/assets/docs/arch-overview.svg)
//!
//! ## Quick Start
//!
//! Add `nativeview` to your `Cargo.toml` (default features enable `core`, `ui`, `router`, and `web-dom`):
//!
//! ```toml
//! [dependencies]
//! nativeview = { version = "=0.2.0", features = ["desktop"] }
//! # Or pick a preset: "headless", "tui", "web", "ssr", "fullstack", "sync", "tv", "docs", "codegen"
//! ```
//!
//! Write declarative components with [`view!`](crate::view::view!), [`#[component]`](crate::component),
//! and fine-grained [`Signal`](crate::reactive::Signal)s:
//!
//! ```rust
//! # #[cfg(feature = "ui")]
//! # fn main() {
//! use nativeview::prelude::*;
//!
//! #[component]
//! fn CounterCard() -> impl View {
//!     let count = Signal::new(0i32);
//!
//!     view! {
//!         ThemeProvider {
//!             Card(nv_style: TypedStyle::new().padding(16.0).gap(12.0).radius(12.0)) {
//!                 Text("Hello from NativeView")
//!                 Text(move || format!("Count: {}", count.get()))
//!                 Button(
//!                     variant: ButtonVariant::Primary,
//!                     on_press: move |()| count.set(count.get() + 1),
//!                 ) {
//!                     Text("Increment")
//!                 }
//!             }
//!         }
//!     }
//! }
//! # }
//! # #[cfg(not(feature = "ui"))]
//! # fn main() {}
//! ```
//!
//! ## Testing UI Headlessly (Zero Window Required)
//!
//! Enable `features = ["headless"]` to mount any [`View`](crate::view::View), compute real Taffy
//! Flexbox/Grid layout, and inspect the resulting tree in unit tests:
//!
//! ```rust
//! # #[cfg(feature = "headless")]
//! # fn main() {
//! use nativeview::abi::FrameId;
//! use nativeview::backends::headless::HeadlessBackend;
//! use nativeview::engine::{StoreBackend, Viewport};
//! use nativeview::prelude::*;
//!
//! #[component]
//! fn Greeting() -> impl View {
//!     view! {
//!         Node(test_id: "root", style: TypedStyle::new().padding(12.0)) {
//!             Text("NativeView Headless")
//!         }
//!     }
//! }
//!
//! let mut surface = ReactiveSurface::new(SurfaceId::ROOT, Greeting::new);
//! let mut backend = HeadlessBackend::new();
//! backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
//!
//! surface.commit_to(FrameId(1), &mut backend).expect("commit");
//! let tree = backend.render_ascii_tree(surface.store());
//! assert!(tree.contains("NativeView Headless"));
//! # }
//! # #[cfg(not(feature = "headless"))]
//! # fn main() {}
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables | Key Modules |
//! | :--- | :--- | :--- |
//! | `core` *(default)* | Data-oriented `NodeStore`, `view!`, push-pull signals, `TypedStyle`, C ABI | `store`, `view`, `reactive`, `style`, `app`, `engine`, `abi` |
//! | `ui` *(default)* | OKLCH 4-polarity design system, 40+ accessible primitives, i18n, UI modules | `ui`, `i18n`, `modules` |
//! | `router` *(default)* | Type-safe nested routing, tabs, modals, and browser history | `router` |
//! | `web-dom` *(default)* | Browser JS/DOM integration (`wasm-bindgen`/`web-sys`/`js-sys`) on `wasm32`; disable for non-browser WASM guests | Forwarded to framework crates |
//! | `devtools` | Opt-in DevTools table reflection, component provenance, and binary protocol | Forwarded to core & desktop crates |
//! | `headless` | Pure-Rust Taffy layout, hit-testing, semantics, and Frame-0 testing | [`backends::headless`](https://docs.rs/nativeview-backend-headless), [`layout`](https://docs.rs/nativeview-layout) |
//! | `desktop` | Embedded `winit` + Skia desktop runner (`Metal` / `Vulkan` / `D3D12` / CPU) | [`backends::skia`](https://docs.rs/nativeview-backend-skia), [`skia_desktop`](https://docs.rs/nativeview-backend-skia-desktop), [`runtime`](https://docs.rs/nativeview-runtime) |
//! | `tui` | Terminal cell-grid backend (`TuiBackend`), 20 TUI module leaves, and motion hooks | [`backends::tui`](https://docs.rs/nativeview-backend-tui), [`tui`](crate::tui), [`layout`](https://docs.rs/nativeview-layout) |
//! | `web-core` | Minimal Web DOM backend, runtime, and islands without optional `web-*` module presets or `ssr` | [`web`](crate::web), [`backends::web`](https://docs.rs/nativeview-backend-web), [`backends::web_runtime`](https://docs.rs/nativeview-backend-web-runtime) |
//! | `web-hydrate` | Opt-in positional SSR DOM hydration on top of `web-core` (zero `ssr`/`base64` dependency) | `web-core` + `hydrate` |
//! | `web` | Standard browser WASM DOM preset (`web-core` + `web-html`, `web-accessibility`, `web-link`, `web-image`, `web-svg`, `web-motion`, `web-paint-effects`, `web-controls`) | [`web`](crate::web), [`backends::web`](https://docs.rs/nativeview-backend-web), [`backends::web_runtime`](https://docs.rs/nativeview-backend-web-runtime) |
//! | `ssr` | Semantic HTML5 SSR, out-of-order streaming Declarative Shadow DOM SSR over Hyper, and 0ms snapshots (enables `web`) | [`ssr`](https://docs.rs/nativeview-ssr), [`server`](https://docs.rs/nativeview-server), [`http_hyper`](https://docs.rs/nativeview-http-hyper), [`query`](https://docs.rs/nativeview-query) |
//! | `rpc` / `rpc-web` / `rpc-wasip2` / `rpc-wire` | Integer-keyed CBOR RPC across Hyper, Fetch, WASI-P2, and QUIC/WT/WSS | [`rpc`](https://docs.rs/nativeview-rpc), [`server`](https://docs.rs/nativeview-server), [`http_hyper`](https://docs.rs/nativeview-http-hyper), [`http_web`](https://docs.rs/nativeview-http-web), [`http_wasip2`](https://docs.rs/nativeview-http-wasip2) |
//! | `query` | Flat-SoA reactive query cache, optimistic layers, and `NV0Q` hydration | [`query`](https://docs.rs/nativeview-query), [`query_view`](https://docs.rs/nativeview-query-view) |
//! | `sync` / `sync-web` / `sync-server` | Sans-I/O CRDT [`SyncDoc`](https://docs.rs/nativeview-sync) rooms and zero-alloc presence | [`sync`](https://docs.rs/nativeview-sync), [`sync_view`](https://docs.rs/nativeview-sync-view), [`sync_web`](https://docs.rs/nativeview-sync-web), [`sync_server`](https://docs.rs/nativeview-sync-server) |
//! | `fullstack` | Convenience preset: `ui` + `router` + `rpc` + `query` + `ssr` + `sync` | All fullstack modules |
//! | `editor` | Headless collaborative CRDT block editor model, commands, and undo/redo | [`editor`](https://docs.rs/nativeview-editor) |
//! | `markdown` / `markdown-math` | Standalone Markdown/MDX views, streaming renderer, native editor, optional LaTeX math | [`markdown`](https://docs.rs/nativeview-markdown), [`mdx`](https://docs.rs/nativeview-mdx), [`math`](https://docs.rs/nativeview-math) (`markdown-math`) |
//! | `docs` | Documentation site shell & MDX/syntax highlighting | [`docs`](https://docs.rs/nativeview-docs), [`markdown`](https://docs.rs/nativeview-markdown), [`mdx`](https://docs.rs/nativeview-mdx) |
//! | `tv` | 2D geometric spatial D-Pad / Gamepad focus engine | [`modules::tv`](https://docs.rs/nativeview-tv) |
//! | `codegen` | Third-party hybrid module authoring and 6-language ABI codegen | [`codegen`](https://docs.rs/nativeview-codegen) |
//! | `full` | All Wave 1 library features combined | Everything |
//!
//! ## Runnable Examples
//!
//! Run the bundled examples directly from the workspace:
//!
//! ```bash
//! cargo run -p nativeview --example 01_counter_headless --features headless
//! cargo run -p nativeview --example 02_styled_card --features headless
//! cargo run -p nativeview --example 03_multiplayer_sync --features sync
//! cargo run -p nativeview --example 04_typed_rpc --features rpc
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

extern crate self as nativeview;

/// Universal C ABI types, domain handles (`NodeId`, `SurfaceId`, `FrameId`), and `NvSceneView`.
#[cfg(feature = "core")]
pub use nativeview_abi as abi;
/// Host-bridge application adapters (`ReactiveRuntimeApp`, `ReactiveSurfaceApp`, multi-surface).
#[cfg(feature = "core")]
pub use nativeview_app as app;
/// Zero-dependency, zero-`unsafe` binary reader/writer (`ByteReader`, `ByteWriter`, `#[derive(NvCodec)]`).
#[cfg(feature = "core")]
pub use nativeview_codec as codec;
/// Portable CRDT primitives (`HlcClock`, `LwwRegister`, `OrSet`, `RgaList`) and `NvCrdtDelta` wire framing.
#[cfg(feature = "core")]
pub use nativeview_crdt as crdt;
/// Framework-agnostic `StoreBackend` trait, `NvApp`, `FrameProfiler`, and crash-atomic persistence.
#[cfg(feature = "core")]
pub use nativeview_engine as engine;
/// Compile-time `no_std` 64-bit `XXH64` hashing (`const_id`, `Key64`, `Xxh64Hasher`).
#[cfg(feature = "core")]
pub use nativeview_hash as hash;
/// Lock-free host service slots (`ServiceSlots`), `NvHostEventBatch`, and `TypedEventBus`.
#[cfg(feature = "core")]
pub use nativeview_host_services as host_services;
/// Multi-framework `SurfaceOrchestrator`, trait environment, channel bus, and window state.
#[cfg(feature = "core")]
pub use nativeview_interop as interop;
/// Analytical spring physics and scrollable momentum kernels.
#[cfg(feature = "core")]
pub use nativeview_physics as physics;
/// Fine-grained push-pull reactive kernel (`Signal`, `LocalSignal`, `Memo`, `StateSlab`, scopes).
#[cfg(feature = "core")]
pub use nativeview_reactive as reactive;
/// Data-oriented word-table `NodeStore`, `Transaction`, `ChangeSet`, and `NV02` wire codec.
#[cfg(feature = "core")]
pub use nativeview_store as store;
/// Composable typed style builder (`TypedStyle`) with state rules and responsive queries.
#[cfg(feature = "core")]
pub use nativeview_style as style;
/// Platform-agnostic core `#[derive(NvTable)]` schemas (`Layout`, `Visual`, `Typography`, etc.).
#[cfg(feature = "core")]
pub use nativeview_tables as tables;
/// Zero-VDOM declarative view layer (`view!`, `#[component]`, `Node`, `Text`, `ReactiveSurface`).
#[cfg(feature = "core")]
pub use nativeview_view as view;

/// Everyday view macros (`#[component]`, `#[story]`, `view!`, `#[derive(FlatState)]`, `#[derive(ReactiveStore)]`).
#[cfg(feature = "core")]
pub use nativeview_view::prelude::{component, story, view, FlatState, ReactiveStore};
/// Story descriptors, contexts, and zero-linker registry (`StorySpec`, `StoryContext`, `StoryRegistry`).
#[cfg(feature = "core")]
pub use nativeview_view::{
    StoryContext, StoryDirection, StoryId, StoryPlatform, StoryPointer, StoryPolarity,
    StoryRegistry, StorySpec,
};

/// Private macro expansion support root used by `view!`, `#[component]`, `#[derive(FlatState)]`,
/// `#[derive(ReactiveStore)]`, and `nativeview-style` macros when invoked through `nativeview`.
#[doc(hidden)]
#[cfg(feature = "core")]
pub mod __macro_support {
    pub use nativeview_abi as abi;
    pub use nativeview_codec as codec;
    pub use nativeview_reactive as reactive;
    pub use nativeview_store as store;
    pub use nativeview_style as style;
    pub use nativeview_view as view;
}

/// Shared Flexbox/Grid layout engine (`TaffyStoreLayout`, `StoreLayoutEngine`, `TextMeasurer`).
#[cfg(any(feature = "headless", feature = "desktop", feature = "tui", feature = "web-core"))]
pub use nativeview_layout as layout;
/// Asynchronous asset sources, decoders, and memory-pressure-aware resource pools.
#[cfg(feature = "desktop")]
pub use nativeview_resources as resources;
/// Host-owned native runtime publishing the unified `NvSceneView` C ABI.
#[cfg(feature = "desktop")]
pub use nv_runtime as runtime;

/// Sans-I/O `NvWireFrame` binary network framing (`wasm32`-clean).
#[cfg(any(feature = "rpc-wire", feature = "sync"))]
pub use nativeview_wire_core as wire_core;
/// Native QUIC / HTTP/3 WebTransport and WebSocket Happy-Eyeballs transport.
#[cfg(any(feature = "rpc-wire", feature = "sync-server"))]
pub use nativeview_wire as wire;

/// Locale resolution, message catalogs, RTL support, and pseudo-localization.
#[cfg(feature = "ui")]
pub use nativeview_i18n as i18n;
/// Portable monotonic timers and debouncing across native and `wasm32`.
#[cfg(any(feature = "ui", feature = "query"))]
pub use nativeview_timer as timer;
/// Headless accessible UI primitives (ARIA state machines, roving focus, top-layer overlays).
#[cfg(feature = "ui")]
pub use nativeview_primitives as primitives;
/// OKLCH 4-polarity design system and accessible headless + styled UI primitives.
#[cfg(feature = "ui")]
pub use nativeview_ui as ui;
/// Sans-IO virtualization core and headless reactive list, grid, masonry, 2D grid, and sliver views.
#[cfg(feature = "ui")]
pub use nativeview_virtual_list as virtual_list;
/// Type-safe nested router, tabs, modals, and platform navigation drivers.
#[cfg(feature = "router")]
pub use nativeview_router as router;

/// Transport-agnostic typed RPC contracts (`Procedure`, `procedures!`, CBOR codec, `Tag64`).
#[cfg(any(feature = "rpc", feature = "rpc-web", feature = "rpc-wasip2"))]
pub use nativeview_rpc as rpc;
/// QUIC / WebTransport / WebSocket streaming transport adapter for `nativeview-rpc`.
#[cfg(feature = "rpc-wire")]
pub use nativeview_rpc_wire as rpc_wire;
/// Sans-I/O RPC & progressive-form HTTP server core (`Server`, `CsrfPolicy`, `CorsPolicy`).
#[cfg(any(feature = "rpc", feature = "rpc-wasip2", feature = "ssr", feature = "sync-server"))]
pub use nativeview_server as server;
/// Out-of-order streaming Declarative Shadow DOM SSR orchestrator (`SsrLocalPool`).
#[cfg(feature = "ssr")]
pub use nativeview_ssr as ssr;

/// Hyper HTTP/1.1 / `tower_service` server adapter and native HTTP client.
#[cfg(any(feature = "ssr", feature = "rpc", feature = "sync-server"))]
pub use nativeview_http_hyper as http_hyper;
/// Minimal-WASM browser `FetchTransport` and lifecycle bridge.
#[cfg(feature = "rpc-web")]
pub use nativeview_http_web as http_web;
/// WASI Preview 2 (`wasi:http/incoming-handler`) edge server adapter.
#[cfg(feature = "rpc-wasip2")]
pub use nativeview_http_wasip2 as http_wasip2;

/// Flat-SoA reactive query cache (`QueryClient`), optimistic layers, and `NV0Q` hydration.
#[cfg(any(feature = "query", feature = "ssr", feature = "rpc-web"))]
pub use nativeview_query as query;
/// Zero-polling `nativeview-view` bindings (`use_query`, `use_action`, `QuerySuspense`, `ActionForm`).
#[cfg(any(feature = "query", feature = "ssr"))]
pub use nativeview_query_view as query_view;

/// Sans-I/O multiplayer CRDT room engine (`SyncDoc`, `PresenceTable`, `Room`, `MemorySyncHub`).
#[cfg(feature = "sync")]
pub use nativeview_sync as sync;
/// Reactive `nativeview-view` hooks and providers for multiplayer `SyncDoc` state and presence.
#[cfg(feature = "sync")]
pub use nativeview_sync_view as sync_view;
/// Browser WebSocket / WebTransport framing driver for `nativeview-sync`.
#[cfg(feature = "sync-web")]
pub use nativeview_sync_web as sync_web;
/// Native Hyper / QUIC multiplayer room server adapter for `nativeview-sync`.
#[cfg(feature = "sync-server")]
pub use nativeview_sync_server as sync_server;

/// Documentation site shell, navigation sidebar, and search UI components.
#[cfg(feature = "docs")]
pub use nativeview_docs as docs;
/// Headless collaborative block editor model, commands, and undo/redo over shared CRDT text.
#[cfg(feature = "editor")]
pub use nativeview_editor as editor;
/// Standalone CommonMark/GFM/MDX views, streaming renderer, and native Markdown editor.
#[cfg(feature = "markdown")]
pub use nativeview_markdown as markdown;
/// Opt-in pure-Rust LaTeX math parser, spoken-text labels, and `MathView` component.
#[cfg(feature = "markdown-math")]
pub use nativeview_math as math;
/// Pure-Rust CommonMark / GFM / MDX parser and syntax highlighter.
#[cfg(any(feature = "markdown", feature = "docs"))]
pub use nativeview_mdx as mdx;

/// Rendering and host backends enabled by Cargo features (`headless`, `desktop`, `tui`, `web`).
pub mod backends {
    /// Headless layout, hit-testing, and semantic tree testing backend.
    #[cfg(feature = "headless")]
    pub use nativeview_backend_headless as headless;
    /// Cross-platform Skia GPU/CPU rendering backend.
    #[cfg(feature = "desktop")]
    pub use nativeview_backend_skia as skia;
    /// Embedded `winit` + Skia desktop window runner.
    #[cfg(feature = "desktop")]
    pub use nativeview_backend_skia_desktop as skia_desktop;
    /// Terminal cell-grid rendering backend (`TuiBackend`).
    #[cfg(feature = "tui")]
    pub use nativeview_backend_tui as tui;
    /// Browser WASM DOM synchronization and SSR HTML emitter backend.
    #[cfg(feature = "web-core")]
    pub use nativeview_backend_web as web;
    /// Browser hydration, hot-reload WebSocket, and multi-window web runtime.
    #[cfg(feature = "web-core")]
    pub use nativeview_backend_web_runtime as web_runtime;
}

/// Top-level convenience alias for [`backends::headless`].
#[cfg(feature = "headless")]
pub use nativeview_backend_headless as headless;
/// Top-level convenience alias for [`backends::skia`].
#[cfg(feature = "desktop")]
pub use nativeview_backend_skia as skia;
/// Web backend re-exports plus batteries-included default web-systems preset
/// ([`web::register_default_web_systems`], [`web::default_web_backend`], [`web::WebAppConfig`]).
#[cfg(feature = "web-core")]
pub mod web;

pub mod modules;

/// Batteries-included Skia desktop helpers and composable [`desktop::SkiaDesktopBridgeBuilder`]
/// registering standard Skia capability systems onto [`backends::skia::SkiaBackend`] and
/// [`backends::skia_desktop`].
#[cfg(feature = "desktop")]
pub mod desktop;

/// Runs apps in a terminal ([`tui::run_reactive_app`]) with all standard controls.
#[cfg(feature = "tui")]
pub mod tui;

/// Third-party capability module authoring and 6-language codegen kit (`feature = "codegen"`).
#[cfg(feature = "codegen")]
pub mod codegen {
    /// Multi-language C++20, Swift, Java/Kotlin, Dart, and TypeScript ABI & hybrid codegen.
    pub use nativeview_codegen as generator;
    /// Proc-macros (`#[nativeview_hybrid_spec]`, `#[nv_hybrid_view]`) for capability modules.
    pub use nativeview_hybrid_macros as hybrid_macros;
    /// Parsed hybrid module IR and Direct-FFI contract schema types.
    pub use nativeview_hybrid_spec as hybrid_spec;
    /// `build.rs` helper crate for compiling module native OS cores cleanly.
    pub use nativeview_module_build as module_build;
}

/// Commonly used types, macros, UI components, routing, query, and sync helpers.
pub mod prelude {
    #[cfg(feature = "core")]
    pub use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify, SurfaceId};
    #[cfg(feature = "core")]
    pub use nativeview_app::prelude::*;
    #[cfg(feature = "core")]
    pub use nativeview_style::{
        cn, create_theme, css_theme, define_tokens, include_css_theme, recipe, tw, ChannelOp,
        ColorExpr, ColorRef, IntoStyleSpec, LengthExpr, PlatformKind, SemanticColor,
        SemanticRadius, SemanticShadow, SemanticTextSize, SlotRecipe, SlotRecipeResolved, StyleEnv,
        StyleList, StyleSpec, ThemeOverride, ThemeValues, TokenId, TypedStyle,
    };
    #[cfg(feature = "core")]
    pub use nativeview_style::{
        pct, px, BoxShape, BoxShapeExt, Callout, Corner, CornerKind, CornerSpec, Cutout, DimCoord,
        EdgeNotch, PolyVertex, ShapeCmd, Side,
    };
    #[cfg(feature = "core")]
    pub use nativeview_view::{
        story, use_length_token, use_style_env, use_theme_scope, use_theme_values, use_token,
        ScopedTheme, StoryContext, StoryDirection, StoryId, StoryPlatform, StoryPointer,
        StoryPolarity, StoryRegistry, StorySpec, ThemeScope,
    };
    #[cfg(feature = "core")]
    pub use nativeview_tables::tables::{FlexWrap, Overflow, TextAlign};
    #[cfg(feature = "router")]
    pub use nativeview_router::view_ui::{
        try_use_back_gesture, try_use_router, try_use_tab_navigator, use_active_modal, use_active_tab,
        use_back_gesture, use_guard, use_leave_guard, use_leave_guard_while, use_params, use_route, use_router, use_tab_navigator,
        use_url_state, EdgeSwipeBack, LeaveAttempt, Link as RouterLink, ModalHost, NavDriver, Navigator,
        NestedOutlet, Outlet, RouteRenderer, RouterProvider, TabNavigator, Tabs, UrlState,
        WebHistoryNavDriver,
    };
    #[cfg(feature = "router")]
    pub use nativeview_router::Routable;
    #[cfg(feature = "ui")]
    pub use nativeview_ui::prelude::*;
    #[cfg(any(feature = "query", feature = "ssr"))]
    pub use nativeview_query_view::prelude::*;
    #[cfg(feature = "sync")]
    pub use nativeview_sync_view::prelude::*;
}
