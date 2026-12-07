//! Cross-platform Rust UI engine driving **real platform-native views**, **Skia GPU canvases**,
//! and **Web WASM + Streaming SSR** from one zero-copy binary IR — with fine-grained push-pull
//! signals, an OKLCH accessible UI kit, typed CBOR RPC, and multiplayer CRDT sync.
//!
//! ![Native View Engine Architecture](https://nativeview.org/assets/docs/arch-overview.svg)
//!
//! ## Quick Start
//!
//! Add `nativeview` to your `Cargo.toml` (default features enable `core`, `ui`, and `router`):
//!
//! ```toml
//! [dependencies]
//! nativeview = { version = "0.1", features = ["desktop"] }
//! # Or pick a preset: "headless", "web", "ssr", "fullstack", "sync", "tv", "docs", "codegen"
//! ```
//!
//! Write declarative components with [`view!`](crate::view::view!), [`#[component]`](crate::component),
//! and fine-grained [`Signal`](crate::reactive::Signal)s:
//!
//! ```rust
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
//! | `headless` | Pure-Rust Taffy layout, hit-testing, semantics, and Frame-0 testing | [`backends::headless`](https://docs.rs/nativeview-backend-headless), [`layout`](https://docs.rs/nativeview-layout) |
//! | `desktop` | Embedded `winit` + Skia desktop runner (`Metal` / `Vulkan` / `D3D12` / CPU) | [`backends::skia`](https://docs.rs/nativeview-backend-skia), [`skia_desktop`](https://docs.rs/nativeview-backend-skia-desktop), [`runtime`](https://docs.rs/nativeview-runtime) |
//! | `web` | Browser WASM DOM sync, hydration, and semantic HTML5 islands | [`backends::web`](https://docs.rs/nativeview-backend-web), [`web_runtime`](https://docs.rs/nativeview-backend-web-runtime) |
//! | `ssr` | Out-of-order streaming Declarative Shadow DOM SSR over Hyper | [`ssr`](https://docs.rs/nativeview-ssr), [`server`](https://docs.rs/nativeview-server), [`http_hyper`](https://docs.rs/nativeview-http-hyper), [`query`](https://docs.rs/nativeview-query) |
//! | `rpc` / `rpc-web` / `rpc-wasip2` / `rpc-wire` | Integer-keyed CBOR RPC across Hyper, Fetch, WASI-P2, and QUIC/WT/WSS | [`rpc`](https://docs.rs/nativeview-rpc), [`server`](https://docs.rs/nativeview-server), [`http_hyper`](https://docs.rs/nativeview-http-hyper), [`http_web`](https://docs.rs/nativeview-http-web), [`http_wasip2`](https://docs.rs/nativeview-http-wasip2) |
//! | `query` | Flat-SoA reactive query cache, optimistic layers, and `NV0Q` hydration | [`query`](https://docs.rs/nativeview-query), [`query_view`](https://docs.rs/nativeview-query-view) |
//! | `sync` / `sync-web` / `sync-server` | Sans-I/O CRDT [`SyncDoc`](https://docs.rs/nativeview-sync) rooms and zero-alloc presence | [`sync`](https://docs.rs/nativeview-sync), [`sync_view`](https://docs.rs/nativeview-sync-view), [`sync_web`](https://docs.rs/nativeview-sync-web), [`sync_server`](https://docs.rs/nativeview-sync-server) |
//! | `fullstack` | Convenience preset: `ui` + `router` + `rpc` + `query` + `ssr` + `sync` | All fullstack modules |
//! | `docs` | Documentation site shell & MDX/syntax highlighting | [`docs`](https://docs.rs/nativeview-docs), [`mdx`](https://docs.rs/nativeview-mdx) |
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

/// Universal C ABI types, domain handles (`NodeId`, `SurfaceId`, `FrameId`), and `NvSceneView`.
#[cfg(feature = "core")]
pub use nativeview_abi as abi;
/// Host-bridge application adapters (`ReactiveRuntimeApp`, `ReactiveSurfaceApp`, multi-surface).
#[cfg(feature = "core")]
pub use nativeview_app as app;
/// Zero-dependency, zero-`unsafe` binary reader/writer (`ByteReader`, `ByteWriter`, `#[derive(NvCodec)]`).
#[cfg(feature = "core")]
pub use nativeview_codec as codec;
/// Framework-agnostic `StoreBackend` trait, `NvApp`, `FrameProfiler`, and crash-atomic persistence.
#[cfg(feature = "core")]
pub use nativeview_engine as engine;
/// Compile-time `no_std` 64-bit `XXH64` hashing (`const_id`, `Key64`, `Xxh64Hasher`).
#[cfg(feature = "core")]
pub use nativeview_hash as hash;
/// Lock-free host service slots (`ServiceSlots`), `NvHostEventBatch`, and `TypedEventBus`.
#[cfg(feature = "core")]
pub use nativeview_host_services as host_services;
/// Multi-framework `SurfaceOrchestrator`, trait environment, CRDT primitives, and window state.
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

/// Everyday view macros (`#[component]`, `view!`, `#[derive(FlatState)]`, `#[derive(ReactiveStore)]`).
#[cfg(feature = "core")]
pub use nativeview_view::prelude::{component, view, FlatState, ReactiveStore};

/// Shared Flexbox/Grid layout engine (`TaffyStoreLayout`, `StoreLayoutEngine`, `TextMeasurer`).
#[cfg(any(feature = "headless", feature = "desktop", feature = "web"))]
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
/// OKLCH 4-polarity design system and accessible headless + styled UI primitives.
#[cfg(feature = "ui")]
pub use nativeview_ui as ui;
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
/// Pure-Rust CommonMark / GFM / MDX parser and syntax highlighter.
#[cfg(feature = "docs")]
pub use nativeview_mdx as mdx;

/// Rendering and host backends enabled by Cargo features (`headless`, `desktop`, `web`).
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
    /// Browser WASM DOM synchronization and SSR HTML emitter backend.
    #[cfg(feature = "web")]
    pub use nativeview_backend_web as web;
    /// Browser hydration, hot-reload WebSocket, and multi-window web runtime.
    #[cfg(feature = "web")]
    pub use nativeview_backend_web_runtime as web_runtime;
}

/// Top-level convenience alias for [`backends::headless`].
#[cfg(feature = "headless")]
pub use nativeview_backend_headless as headless;
/// Top-level convenience alias for [`backends::skia`].
#[cfg(feature = "desktop")]
pub use nativeview_backend_skia as skia;
/// Top-level convenience alias for [`backends::web`].
#[cfg(feature = "web")]
pub use nativeview_backend_web as web;

/// Wave 1 capability modules enabled by Cargo features (`ui`, `web`, `docs`, `tv`).
pub mod modules {
    /// Cross-platform ARIA roles, live regions, and table accessibility semantics.
    #[cfg(feature = "ui")]
    pub use nativeview_accessibility as accessibility;
    /// Adaptive system paint colors and semantic tones across platforms.
    #[cfg(feature = "ui")]
    pub use nativeview_adaptive_paint as adaptive_paint;
    /// Pure-Rust data-visualization module (line, bar, area, heatmap, squarified treemap).
    #[cfg(feature = "ui")]
    pub use nativeview_charts as charts;
    /// Cross-platform OS clipboard Direct-FFI capability module.
    #[cfg(feature = "docs")]
    pub use nativeview_clipboard as clipboard;
    /// OS-native live countdown/relative date text formatting module.
    #[cfg(feature = "ui")]
    pub use nativeview_date_text as date_text;
    /// Radial, arc, and linear gauge indicator module.
    #[cfg(feature = "ui")]
    pub use nativeview_gauge as gauge;
    /// Async image decoding, fit/sampling modes, and `ImageSrc` table module.
    #[cfg(feature = "ui")]
    pub use nativeview_image as image;
    /// Interactive Web island hydration boundary module.
    #[cfg(any(feature = "web", feature = "docs"))]
    pub use nativeview_island as island;
    /// External URL opening and inbound OS deep-link capability module.
    #[cfg(feature = "ui")]
    pub use nativeview_linking as linking;
    /// Aspect-ratio media fit & crop rectangle math shared by images, video, and camera.
    #[cfg(feature = "ui")]
    pub use nativeview_media_fit as media_fit;
    /// Declarative spring and keyframe motion animation module.
    #[cfg(feature = "ui")]
    pub use nativeview_motion as motion;
    /// Determinate and indeterminate progress indicator module.
    #[cfg(feature = "ui")]
    pub use nativeview_progress as progress;
    /// Configurable deceleration, rubber-band, and snap scroll-physics module.
    #[cfg(any(feature = "ui", feature = "desktop"))]
    pub use nativeview_scroll_physics as scroll_physics;
    /// Platform-aware keyboard shortcut registration and chord matching module.
    #[cfg(feature = "ui")]
    pub use nativeview_shortcuts as shortcuts;
    /// OS appearance polarity, locale, and reduced-motion detection module.
    #[cfg(feature = "docs")]
    pub use nativeview_system_env as system_env;
    /// Native single/multi-line text input, IME, selection, and autofill hints module.
    #[cfg(feature = "ui")]
    pub use nativeview_text_input as text_input;
    /// Skia direct-paint renderer and editing host for `nativeview-text-input` (`nv.text_input`).
    #[cfg(feature = "desktop")]
    pub use nativeview_text_input_skia as text_input_skia;
    /// Accessible switch/checkbox toggle primitive module.
    #[cfg(feature = "ui")]
    pub use nativeview_toggle as toggle;
    /// 2D geometric spatial focus navigation for TV remotes and gamepads.
    #[cfg(feature = "tv")]
    pub use nativeview_tv as tv;
    /// Semantic HTML5 tag & attribute table module for web/SSR targets.
    #[cfg(any(feature = "ui", feature = "web"))]
    pub use nativeview_web_html as web_html;
    /// Web DOM leaf rendering `nativeview-web-html` semantic tags.
    #[cfg(feature = "web")]
    pub use nativeview_web_html_web as web_html_web;
}

/// Batteries-included Skia desktop helpers registering standard Skia capability systems
/// (`TextInputSkiaSystem`) onto [`backends::skia::SkiaBackend`] and [`backends::skia_desktop`].
#[cfg(feature = "desktop")]
pub mod desktop {
    use std::path::PathBuf;
    use std::sync::Arc;

    use nativeview_abi::SurfaceId;
    use nativeview_backend_skia::SkiaBackend;
    use nativeview_backend_skia_desktop::{
        render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
        CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
        MinimalDesktopHostBridge, ShellSkiaBackend,
    };
    use nativeview_interop::{AppPresence, SurfacePresentation};
    use nativeview_layout::StoreLayoutEngine;
    use nativeview_text_input_skia::TextInputSkiaSystem;
    use nativeview_view::View;

    /// Registers standard Skia capability table systems (`TextInputSkiaSystem`) on `backend` so
    /// controls such as `TextInput` / `Input` paint their value and placeholder on frame 1.
    pub fn register_standard_skia_systems<L: StoreLayoutEngine>(backend: &mut SkiaBackend<L>) {
        backend.register_table_system(TextInputSkiaSystem::new());
    }

    /// Standard desktop host bridge wrapping [`MinimalDesktopHostBridge`] and automatically
    /// registering [`TextInputSkiaSystem`] onto every created [`ShellSkiaBackend`].
    pub struct StandardSkiaDesktopBridge {
        inner: Arc<MinimalDesktopHostBridge>,
    }

    impl StandardSkiaDesktopBridge {
        /// Creates a new [`StandardSkiaDesktopBridge`].
        #[must_use]
        pub fn new() -> Arc<Self> {
            Arc::new(Self {
                inner: MinimalDesktopHostBridge::new(),
            })
        }
    }

    impl DesktopHostBridge for StandardSkiaDesktopBridge {
        fn core_services(&self) -> &Arc<CoreHostServices> {
            self.inner.core_services()
        }

        fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
            register_standard_skia_systems(backend);
        }

        fn register_initial_surface(
            &self,
            surface_id: SurfaceId,
            surface_key: &str,
            presentation: SurfacePresentation,
            presence: AppPresence,
        ) {
            self.inner
                .register_initial_surface(surface_id, surface_key, presentation, presence);
        }

        fn on_os_surface_closed(&self, surface_id: SurfaceId) {
            self.inner.on_os_surface_closed(surface_id);
        }

        fn active_modal_blocker(&self, surface_id: SurfaceId) -> Option<SurfaceId> {
            self.inner.active_modal_blocker(surface_id)
        }
    }

    /// Runs an in-process reactive [`View`] in a live Skia desktop window with
    /// [`StandardSkiaDesktopBridge`] (`TextInputSkiaSystem` registered and live OS Light/Dark
    /// theme switching active).
    pub fn run_app<V: View + 'static>(
        options: DesktopPreviewOptions,
        root: impl FnOnce() -> V + 'static,
    ) -> Result<(), DesktopHostError> {
        run_reactive_app_with_bridge(options, StandardSkiaDesktopBridge::new(), root)
    }

    /// Headlessly renders one frame of an in-process reactive [`View`] with
    /// [`StandardSkiaDesktopBridge`] and writes a PNG or `P6` PPM screenshot.
    pub fn render_headless_screenshot<V: View + 'static>(
        options: DesktopPreviewOptions,
        screenshot_path: PathBuf,
        root: impl FnOnce() -> V + 'static,
    ) -> Result<(), DesktopHostError> {
        render_reactive_headless_screenshot_with_bridge(
            options,
            screenshot_path,
            StandardSkiaDesktopBridge::new(),
            root,
        )
    }
}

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
    pub use nativeview_style::TypedStyle;
    #[cfg(feature = "core")]
    pub use nativeview_tables::tables::{FlexWrap, Overflow, TextAlign};
    #[cfg(feature = "router")]
    pub use nativeview_router::view_ui::{
        try_use_router, try_use_tab_navigator, use_active_modal, use_active_tab,
        use_params, use_query as use_route_query, use_route, use_router,
        use_tab_navigator, Link as RouterLink, ModalHost, NavDriver, Navigator, Outlet,
        RouteRenderer, RouterProvider, TabNavigator, Tabs, WebHistoryNavDriver,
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
