//! Umbrella facade crate for `nativeview` — re-exporting the core IR, reactive view layer,
//! app bridge, UI kit, router, fullstack RPC/query/sync/SSR crates, backends, and Wave 1
//! capability modules behind ergonomic Cargo feature flags.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

#[cfg(feature = "core")]
pub use nativeview_abi as abi;
#[cfg(feature = "core")]
pub use nativeview_app as app;
#[cfg(feature = "core")]
pub use nativeview_codec as codec;
#[cfg(feature = "core")]
pub use nativeview_engine as engine;
#[cfg(feature = "core")]
pub use nativeview_hash as hash;
#[cfg(feature = "core")]
pub use nativeview_host_services as host_services;
#[cfg(feature = "core")]
pub use nativeview_interop as interop;
#[cfg(feature = "core")]
pub use nativeview_physics as physics;
#[cfg(feature = "core")]
pub use nativeview_reactive as reactive;
#[cfg(feature = "core")]
pub use nativeview_store as store;
#[cfg(feature = "core")]
pub use nativeview_style as style;
#[cfg(feature = "core")]
pub use nativeview_tables as tables;
#[cfg(feature = "core")]
pub use nativeview_view as view;

#[cfg(feature = "core")]
pub use nativeview_view::prelude::{component, view, FlatState, ReactiveStore};

#[cfg(any(feature = "headless", feature = "desktop", feature = "web"))]
pub use nativeview_layout as layout;
#[cfg(feature = "desktop")]
pub use nativeview_resources as resources;
#[cfg(feature = "desktop")]
pub use nv_runtime as runtime;

#[cfg(any(feature = "rpc-wire", feature = "sync"))]
pub use nativeview_wire_core as wire_core;
#[cfg(any(feature = "rpc-wire", feature = "sync-server"))]
pub use nativeview_wire as wire;

#[cfg(feature = "ui")]
pub use nativeview_i18n as i18n;
#[cfg(any(feature = "ui", feature = "query"))]
pub use nativeview_timer as timer;
#[cfg(feature = "ui")]
pub use nativeview_ui as ui;
#[cfg(feature = "router")]
pub use nativeview_router as router;

#[cfg(any(feature = "rpc", feature = "rpc-web", feature = "rpc-wasip2"))]
pub use nativeview_rpc as rpc;
#[cfg(feature = "rpc-wire")]
pub use nativeview_rpc_wire as rpc_wire;
#[cfg(any(feature = "rpc", feature = "rpc-wasip2", feature = "ssr", feature = "sync-server"))]
pub use nativeview_server as server;
#[cfg(feature = "ssr")]
pub use nativeview_ssr as ssr;

#[cfg(any(feature = "ssr", feature = "rpc", feature = "sync-server"))]
pub use nativeview_http_hyper as http_hyper;
#[cfg(feature = "rpc-web")]
pub use nativeview_http_web as http_web;
#[cfg(feature = "rpc-wasip2")]
pub use nativeview_http_wasip2 as http_wasip2;

#[cfg(any(feature = "query", feature = "ssr", feature = "rpc-web"))]
pub use nativeview_query as query;
#[cfg(any(feature = "query", feature = "ssr"))]
pub use nativeview_query_view as query_view;

#[cfg(feature = "sync")]
pub use nativeview_sync as sync;
#[cfg(feature = "sync")]
pub use nativeview_sync_view as sync_view;
#[cfg(feature = "sync-web")]
pub use nativeview_sync_web as sync_web;
#[cfg(feature = "sync-server")]
pub use nativeview_sync_server as sync_server;

#[cfg(feature = "docs")]
pub use nativeview_docs as docs;
#[cfg(feature = "docs")]
pub use nativeview_mdx as mdx;

/// Rendering and host backends enabled by Cargo features (`headless`, `desktop`, `web`).
pub mod backends {
    #[cfg(feature = "headless")]
    pub use nativeview_backend_headless as headless;
    #[cfg(feature = "desktop")]
    pub use nativeview_backend_skia as skia;
    #[cfg(feature = "desktop")]
    pub use nativeview_backend_skia_desktop as skia_desktop;
    #[cfg(feature = "web")]
    pub use nativeview_backend_web as web;
    #[cfg(feature = "web")]
    pub use nativeview_backend_web_runtime as web_runtime;
}

/// Convenience re-exports for enabled backends (`headless`, `skia`, `web`).
#[cfg(feature = "headless")]
pub use nativeview_backend_headless as headless;
#[cfg(feature = "desktop")]
pub use nativeview_backend_skia as skia;
#[cfg(feature = "web")]
pub use nativeview_backend_web as web;

/// Wave 1 capability modules enabled by Cargo features (`ui`, `web`, `docs`, `tv`).
pub mod modules {
    #[cfg(feature = "ui")]
    pub use nativeview_accessibility as accessibility;
    #[cfg(feature = "ui")]
    pub use nativeview_adaptive_paint as adaptive_paint;
    #[cfg(feature = "ui")]
    pub use nativeview_charts as charts;
    #[cfg(feature = "docs")]
    pub use nativeview_clipboard as clipboard;
    #[cfg(feature = "ui")]
    pub use nativeview_date_text as date_text;
    #[cfg(feature = "ui")]
    pub use nativeview_gauge as gauge;
    #[cfg(feature = "ui")]
    pub use nativeview_image as image;
    #[cfg(any(feature = "web", feature = "docs"))]
    pub use nativeview_island as island;
    #[cfg(feature = "ui")]
    pub use nativeview_linking as linking;
    #[cfg(feature = "ui")]
    pub use nativeview_media_fit as media_fit;
    #[cfg(feature = "ui")]
    pub use nativeview_motion as motion;
    #[cfg(feature = "ui")]
    pub use nativeview_progress as progress;
    #[cfg(any(feature = "ui", feature = "desktop"))]
    pub use nativeview_scroll_physics as scroll_physics;
    #[cfg(feature = "ui")]
    pub use nativeview_shortcuts as shortcuts;
    #[cfg(feature = "docs")]
    pub use nativeview_system_env as system_env;
    #[cfg(feature = "ui")]
    pub use nativeview_text_input as text_input;
    #[cfg(feature = "ui")]
    pub use nativeview_toggle as toggle;
    #[cfg(feature = "tv")]
    pub use nativeview_tv as tv;
    #[cfg(any(feature = "ui", feature = "web"))]
    pub use nativeview_web_html as web_html;
    #[cfg(feature = "web")]
    pub use nativeview_web_html_web as web_html_web;
}

/// Third-party capability module authoring and codegen kit (`feature = "codegen"`).
#[cfg(feature = "codegen")]
pub mod codegen {
    pub use nativeview_codegen as generator;
    pub use nativeview_hybrid_macros as hybrid_macros;
    pub use nativeview_hybrid_spec as hybrid_spec;
    pub use nativeview_module_build as module_build;
}

/// Commonly used types, macros, UI components, and routing helpers.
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
        try_use_navigator, try_use_router, try_use_tab_navigator, use_active_modal, use_active_tab,
        use_navigator, use_params, use_query as use_route_query, use_route, use_router,
        use_tab_navigator, Link as RouterLink, ModalHost, NavDriver, Navigator, Outlet,
        RouteRenderer, RouterProvider, TabNavigator, TabRouterProvider, Tabs, WebHistoryNavDriver,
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
