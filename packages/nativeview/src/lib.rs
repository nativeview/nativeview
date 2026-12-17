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
//! nativeview = { version = "=0.1.0", features = ["desktop"] }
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

/// Everyday view macros (`#[component]`, `view!`, `#[derive(FlatState)]`, `#[derive(ReactiveStore)]`).
#[cfg(feature = "core")]
pub use nativeview_view::prelude::{component, view, FlatState, ReactiveStore};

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

/// Wave 1 capability modules enabled by Cargo features (`ui`, `web`, `docs`, `tv`).
pub mod modules {
    /// Cross-platform ARIA roles, live regions, and table accessibility semantics.
    #[cfg(any(feature = "ui", feature = "web-accessibility"))]
    pub use nativeview_accessibility as accessibility;
    /// Web DOM & SSR leaf adapters for `nv.table_semantics` and `nv.set_semantics`.
    #[cfg(feature = "web-accessibility")]
    pub use nativeview_accessibility_web as accessibility_web;
    /// Adaptive system paint colors and semantic tones across platforms.
    #[cfg(feature = "ui")]
    pub use nativeview_adaptive_paint as adaptive_paint;
    /// Native button (`nv.button`) and unstyled pressable (`nv.pressable`) module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_button as button;
    /// Skia leaf adapter painting standalone `nv.button` nodes (`ButtonSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_button_skia as button_skia;
    /// Terminal leaf adapter painting standalone `nv.button` nodes (`ButtonTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_button_tui as button_tui;
    /// Web DOM & SSR leaf adapters for `nv.button` and `nv.pressable`.
    #[cfg(feature = "web-controls")]
    pub use nativeview_button_web as button_web;
    /// Declarative 2D Canvas table (`nv.canvas`), `CanvasPainter`, and `DrawList`.
    #[cfg(any(feature = "desktop", feature = "tui"))]
    pub use nativeview_canvas as canvas;
    /// Skia leaf adapter painting `nv.canvas` nodes (`CanvasSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_canvas_skia as canvas_skia;
    /// Terminal leaf adapter painting `nv.canvas` nodes (`CanvasTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_canvas_tui as canvas_tui;
    /// Pure-Rust data-visualization module (line, bar, area, heatmap, squarified treemap).
    #[cfg(any(feature = "ui", feature = "tui"))]
    pub use nativeview_charts as charts;
    /// Terminal leaf adapter painting `nv.chart` nodes (`ChartsTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_charts_tui as charts_tui;
    /// Tri-state native checkbox (`nv.checkbox`) schema, policy, and layout hook module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_checkbox as checkbox;
    /// Skia leaf adapter painting standalone `nv.checkbox` controls (`CheckboxSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_checkbox_skia as checkbox_skia;
    /// Terminal leaf adapter painting standalone `nv.checkbox` controls (`CheckboxTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_checkbox_tui as checkbox_tui;
    /// Web DOM & SSR leaf adapter for `nv.checkbox` (`CheckboxWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_checkbox_web as checkbox_web;
    /// Cross-platform OS clipboard Direct-FFI capability module.
    #[cfg(feature = "docs")]
    pub use nativeview_clipboard as clipboard;
    /// Native color picker (`nv.color_picker`) schema, hex codec, `ColorPickerEvent` ABI, policy, and layout hook module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_color_picker as color_picker;
    /// Skia leaf adapter painting standalone `nv.color_picker` swatches (`ColorPickerSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_color_picker_skia as color_picker_skia;
    /// Terminal leaf adapter painting standalone `nv.color_picker` swatches (`ColorPickerTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_color_picker_tui as color_picker_tui;
    /// Web DOM & SSR leaf adapter for `nv.color_picker` (`ColorPickerWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_color_picker_web as color_picker_web;
    /// Native date picker (`nv.date_picker`) schema, calendar helpers, policy, and layout hook module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_date_picker as date_picker;
    /// Skia leaf adapter painting standalone `nv.date_picker` controls (`DatePickerSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_date_picker_skia as date_picker_skia;
    /// Terminal leaf adapter painting standalone `nv.date_picker` controls (`DatePickerTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_date_picker_tui as date_picker_tui;
    /// Web DOM & SSR leaf adapter for `nv.date_picker` (`DatePickerWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_date_picker_web as date_picker_web;
    /// OS-native live countdown/relative date text formatting module.
    #[cfg(any(feature = "ui", feature = "tui"))]
    pub use nativeview_date_text as date_text;
    /// Terminal leaf adapter painting `nv.date_text` nodes (`DateTextTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_date_text_tui as date_text_tui;
    /// Radial, arc, and linear gauge indicator module.
    #[cfg(any(feature = "ui", feature = "tui"))]
    pub use nativeview_gauge as gauge;
    /// Terminal leaf adapter painting `nv.gauge` nodes (`GaugeTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_gauge_tui as gauge_tui;
    /// Composable multi-touch and trackpad gestures: recognizers, composition, cross-node
    /// relations, and (`ui`) the `view!` modifiers (`gestures::view::NodeGestureExt`).
    #[cfg(any(feature = "ui", feature = "desktop"))]
    pub use nativeview_gestures as gestures;
    /// Generic retained instanced 2D GPU canvas (`GpuScene2D`, `Camera2D`, `GlyphAtlas`).
    #[cfg(any(feature = "gpu-canvas-skia", feature = "tui"))]
    pub use nativeview_gpu_canvas as gpu_canvas;
    /// Skia external-texture GPU surface bridge (`GpuSurfaceSkiaSystem`, `CosmicGlyphRasterizer`).
    #[cfg(feature = "gpu-canvas-skia")]
    pub use nativeview_gpu_canvas_skia as gpu_canvas_skia;
    /// Terminal leaf adapter presenting `nv.gpu_surface` frames (`GpuCanvasTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_gpu_canvas_tui as gpu_canvas_tui;
    /// Async image decoding, fit/sampling modes, and `ImageSrc` table module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-image"))]
    pub use nativeview_image as image;
    /// Skia direct-paint leaf adapter for `nv.image` (`ImageSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_image_skia as image_skia;
    /// Terminal leaf adapter painting `nv.image` nodes (`ImageTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_image_tui as image_tui;
    /// Web DOM & SSR leaf adapter for `nv.image` (`ImageWebSystem`).
    #[cfg(feature = "web-image")]
    pub use nativeview_image_web as image_web;
    /// Interactive Web island hydration boundary module.
    #[cfg(any(feature = "web-core", feature = "docs"))]
    pub use nativeview_island as island;
    /// External URL opening and inbound OS deep-link capability module.
    #[cfg(any(feature = "ui", feature = "web-link"))]
    pub use nativeview_linking as linking;
    /// Web DOM & SSR leaf adapter for `nv.link` (`LinkWebSystem`).
    #[cfg(feature = "web-link")]
    pub use nativeview_linking_web as linking_web;
    /// Aspect-ratio media fit & crop rectangle math shared by images, video, and camera.
    #[cfg(feature = "ui")]
    pub use nativeview_media_fit as media_fit;
    /// Declarative spring and keyframe motion animation module.
    #[cfg(any(feature = "ui", feature = "tui", feature = "web-motion"))]
    pub use nativeview_motion as motion;
    /// Web DOM & SSR leaf adapter for `nv.motion` (`MotionWebSystem`).
    #[cfg(feature = "web-motion")]
    pub use nativeview_motion_web as motion_web;
    /// Background pattern style table and builders (filters and backdrop filters are core
    /// `TypedStyle` properties).
    #[cfg(feature = "web-paint-effects")]
    pub use nativeview_paint_effects as paint_effects;
    /// Web stylesheet adapters for the paint effects module.
    #[cfg(feature = "web-paint-effects")]
    pub use nativeview_paint_effects_web as paint_effects_web;
    /// Determinate and indeterminate progress indicator module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_progress as progress;
    /// Skia leaf adapter painting `nv.progress` bars (`ProgressSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_progress_skia as progress_skia;
    /// Terminal leaf adapter painting `nv.progress` bars (`ProgressTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_progress_tui as progress_tui;
    /// Web DOM & SSR leaf adapter for `nv.progress` (`ProgressWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_progress_web as progress_web;
    /// Configurable deceleration, rubber-band, and snap scroll-physics module.
    #[cfg(any(feature = "ui", feature = "desktop"))]
    pub use nativeview_scroll_physics as scroll_physics;
    /// Native segmented control (`nv.segmented_control`) schema, `SegmentedOptions` resource, `SegmentedControlEvent` ABI, policy, and layout hook module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_segmented_control as segmented_control;
    /// Skia leaf adapter painting standalone `nv.segmented_control` controls (`SegmentedControlSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_segmented_control_skia as segmented_control_skia;
    /// Terminal leaf adapter painting standalone `nv.segmented_control` controls (`SegmentedControlTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_segmented_control_tui as segmented_control_tui;
    /// Web DOM & SSR leaf adapter for `nv.segmented_control` (`SegmentedControlWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_segmented_control_web as segmented_control_web;
    /// Native select (`nv.select`) schema, `SelectOptions` resource, `SelectEvent` ABI, policy, and layout hook module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_select as select;
    /// Skia leaf adapter painting standalone `nv.select` controls (`SelectSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_select_skia as select_skia;
    /// Terminal leaf adapter painting standalone `nv.select` controls (`SelectTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_select_tui as select_tui;
    /// Web DOM & SSR leaf adapter for `nv.select` (`SelectWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_select_web as select_web;
    /// Shader preset and custom WGSL surface table (`nv.shader`) module.
    #[cfg(feature = "tui")]
    pub use nativeview_shader as shader;
    /// Terminal leaf adapter painting `nv.shader` surfaces (`ShaderTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_shader_tui as shader_tui;
    /// Native OS share sheet capability module (`ShareService`, `SharePayload`, `ShareResult`).
    #[cfg(feature = "ui")]
    pub use nativeview_share as share;
    /// Platform-aware keyboard shortcut registration and chord matching module.
    #[cfg(feature = "ui")]
    pub use nativeview_shortcuts as shortcuts;
    /// Native slider (`nv.slider`) schema, `SliderEvent` ABI, policy, and layout hook module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_slider as slider;
    /// Skia leaf adapter painting standalone `nv.slider` controls (`SliderSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_slider_skia as slider_skia;
    /// Terminal leaf adapter painting standalone `nv.slider` controls (`SliderTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_slider_tui as slider_tui;
    /// Web DOM & SSR leaf adapter for `nv.slider` (`SliderWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_slider_web as slider_web;
    /// Native OS launch screen hold, geometry metrics, and handoff transitions (`SplashService`, `SplashHandoff`).
    #[cfg(feature = "ui")]
    pub use nativeview_splash as splash;
    /// Native stepper (`nv.stepper`) schema, `StepperEvent` ABI, policy, and layout hook module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_stepper as stepper;
    /// Skia leaf adapter painting standalone `nv.stepper` controls (`StepperSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_stepper_skia as stepper_skia;
    /// Terminal leaf adapter painting standalone `nv.stepper` controls (`StepperTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_stepper_tui as stepper_tui;
    /// Web DOM & SSR leaf adapter for `nv.stepper` (`StepperWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_stepper_web as stepper_web;
    /// Retained vector picture (`nv.svg`) module.
    #[cfg(any(feature = "tui", feature = "web-svg"))]
    pub use nativeview_svg as svg;
    /// Terminal leaf adapter painting `nv.svg` vector graphics (`SvgTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_svg_tui as svg_tui;
    /// Web DOM & SSR leaf adapter for `nv.svg` (`SvgWebSystem`).
    #[cfg(feature = "web-svg")]
    pub use nativeview_svg_web as svg_web;
    /// OS appearance polarity, locale, and reduced-motion detection module.
    #[cfg(feature = "docs")]
    pub use nativeview_system_env as system_env;
    /// Native single/multi-line text input, IME, selection, and autofill hints module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_text_input as text_input;
    /// Skia direct-paint renderer and editing host for `nativeview-text-input` (`nv.text_input`).
    #[cfg(feature = "desktop")]
    pub use nativeview_text_input_skia as text_input_skia;
    /// Terminal direct-paint renderer and editing host for `nv.text_input` (`TextInputTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_text_input_tui as text_input_tui;
    /// Web DOM & SSR leaf adapter for `nv.text_input` (`TextInputWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_text_input_web as text_input_web;
    /// Native time picker (`nv.time_picker`) schema, wall-clock helpers, `TimePickerEvent` ABI, policy, and layout hook module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_time_picker as time_picker;
    /// Skia leaf adapter painting standalone `nv.time_picker` controls (`TimePickerSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_time_picker_skia as time_picker_skia;
    /// Terminal leaf adapter painting standalone `nv.time_picker` controls (`TimePickerTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_time_picker_tui as time_picker_tui;
    /// Web DOM & SSR leaf adapter for `nv.time_picker` (`TimePickerWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_time_picker_web as time_picker_web;
    /// Accessible switch/checkbox toggle primitive module.
    #[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
    pub use nativeview_toggle as toggle;
    /// Skia leaf adapter painting standalone `nv.toggle` switches (`ToggleSkiaSystem`).
    #[cfg(feature = "desktop")]
    pub use nativeview_toggle_skia as toggle_skia;
    /// Terminal leaf adapter painting standalone `nv.toggle` switches (`ToggleTuiSystem`).
    #[cfg(feature = "tui")]
    pub use nativeview_toggle_tui as toggle_tui;
    /// Web DOM & SSR leaf adapter for `nv.toggle` (`ToggleWebSystem`).
    #[cfg(feature = "web-controls")]
    pub use nativeview_toggle_web as toggle_web;
    /// 2D geometric spatial focus navigation for TV remotes and gamepads.
    #[cfg(feature = "tv")]
    pub use nativeview_tv as tv;
    /// Cross-platform browser OAuth / SSO authentication capability module.
    #[cfg(feature = "ui")]
    pub use nativeview_web_auth as web_auth;
    /// Semantic HTML5 tag & attribute table module for web/SSR targets.
    #[cfg(any(feature = "ui", feature = "web-html"))]
    pub use nativeview_web_html as web_html;
    /// Web DOM leaf rendering `nativeview-web-html` semantic tags.
    #[cfg(feature = "web-html")]
    pub use nativeview_web_html_web as web_html_web;
}

/// Batteries-included Skia desktop helpers and composable [`desktop::SkiaDesktopBridgeBuilder`]
/// registering standard Skia capability systems onto [`backends::skia::SkiaBackend`] and
/// [`backends::skia_desktop`].
#[cfg(feature = "desktop")]
pub mod desktop;

/// Terminal TUI helpers registering standard TUI capability systems onto [`backends::tui::TuiBackend`].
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
        cn, create_theme, css_theme, define_tokens, include_css_theme, recipe, tw, ColorExpr,
        ColorRef, IntoStyleSpec, LengthExpr, PlatformKind, SemanticColor, SemanticRadius,
        SemanticShadow, SemanticTextSize, SlotRecipe, SlotRecipeResolved, StyleEnv, StyleList,
        StyleSpec, ThemeOverride, ThemeValues, TokenId, TypedStyle,
    };
    #[cfg(feature = "core")]
    pub use nativeview_style::{
        pct, px, BoxShape, Callout, Corner, CornerKind, CornerSpec, Cutout, DimCoord, EdgeNotch,
        PolyVertex, ShapeCmd, Side,
    };
    #[cfg(feature = "core")]
    pub use nativeview_view::{
        use_length_token, use_style_env, use_theme_scope, use_theme_values, use_token,
        ScopedTheme, ThemeScope,
    };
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
