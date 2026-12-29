//! Ergonomic code-split route helpers (`lazy_route`, `define_split_route!`) and adaptive 3-column
//! [`NavigationSplitView`] + trailing `.inspector` workspace layout.

mod columns;
mod controller;
mod geometry;

use nativeview_view::{AnyView, LazyView, SplitChunk, SuspenseBoundary, View};

pub use columns::NavigationSplitView;
pub use controller::{try_use_split_view, use_split_view, SplitViewController};
pub use geometry::{
    compute_split_geometry, SplitBreakpoints, SplitColumn, SplitColumnVisibility,
    SplitColumnWidths, SplitLayoutGeometry, SplitLayoutStyle, SplitSizeClass,
    DEFAULT_SPLIT_COMPACT_BREAKPOINT_PX, DEFAULT_SPLIT_EXPANDED_BREAKPOINT_PX,
};

/// Wraps a [`SplitChunk`] into a type-erased [`AnyView`] ready for [`crate::RouteRenderer`] arms.
///
/// - On native targets (`not(target_arch = "wasm32")`), mounts synchronously on Frame 0.
/// - On `wasm32`, loads the chunk asynchronously and suspends any enclosing [`SuspenseBoundary`].
#[inline]
pub fn lazy_route(chunk: SplitChunk) -> AnyView {
    AnyView::new(LazyView::from_split(chunk))
}

/// Wraps a [`SplitChunk`] into a type-erased [`AnyView`] with a local loading `fallback`.
///
/// - On native targets (`not(target_arch = "wasm32")`), mounts synchronously on Frame 0.
/// - On `wasm32`, renders `fallback()` while the `.wasm` chunk is loading.
#[inline]
pub fn lazy_route_with_fallback<FV: View + 'static>(
    chunk: SplitChunk,
    fallback: impl Fn() -> FV + 'static,
) -> AnyView {
    AnyView::new(LazyView::from_split(chunk).fallback(fallback))
}

/// Wraps a [`SplitChunk`] inside a [`SuspenseBoundary`] and erases it to [`AnyView`].
///
/// - On native targets (`not(target_arch = "wasm32")`), resolves synchronously on Frame 0 without
///   flashing `fallback`.
/// - On `wasm32`, suspends the boundary and renders `fallback()` until the `.wasm` chunk resolves.
#[inline]
pub fn lazy_route_with_suspense<FV: View + 'static>(
    chunk: SplitChunk,
    fallback: impl Fn() -> FV + 'static,
) -> AnyView {
    AnyView::new(SuspenseBoundary::new(LazyView::from_split(chunk), fallback))
}

/// Declares a code-split route view constructor bound to a compile-time-validated `chunk_id`.
///
/// Builds directly on [`nativeview_view::define_split_view!`] and returns [`nativeview_view::AnyView`]
/// so it drops straight into [`crate::RouteRenderer`] match arms:
///
/// ```rust
/// use nativeview_router::define_split_route;
/// use nativeview_view::Text;
///
/// define_split_route!(pub settings_route, "settings", || Text("Settings"));
/// define_split_route!(
///     pub profile_route,
///     "profile",
///     |user: String| Text(user),
///     fallback: || Text("Loading profile...")
/// );
/// ```
#[macro_export]
macro_rules! define_split_route {
    // 0-arg variants
    ($vis:vis $name:ident, $chunk_id:literal, || $body:expr $(,)?) => {
        $vis fn $name() -> $crate::__nativeview_view::AnyView {
            $crate::__nativeview_view::define_split_view!(__nv_split_route_chunk, $chunk_id, || $body);
            $crate::view_ui::lazy_route(__nv_split_route_chunk())
        }
    };
    ($vis:vis $name:ident, $chunk_id:literal, || $body:expr, fallback: $fallback:expr $(,)?) => {
        $vis fn $name() -> $crate::__nativeview_view::AnyView {
            $crate::__nativeview_view::define_split_view!(__nv_split_route_chunk, $chunk_id, || $body);
            $crate::view_ui::lazy_route_with_fallback(__nv_split_route_chunk(), $fallback)
        }
    };
    ($vis:vis $name:ident, $chunk_id:literal, setup: |$cx:ident| $setup:expr, || $body:expr $(,)?) => {
        $crate::define_split_route!($vis $name, $chunk_id, || $body, setup: |$cx| $setup);
    };
    ($vis:vis $name:ident, $chunk_id:literal, setup: |$cx:ident| $setup:expr, || $body:expr, fallback: $fallback:expr $(,)?) => {
        $crate::define_split_route!($vis $name, $chunk_id, || $body, setup: |$cx| $setup, fallback: $fallback);
    };
    ($vis:vis $name:ident, $chunk_id:literal, || $body:expr, fallback: $fallback:expr, setup: |$cx:ident| $setup:expr $(,)?) => {
        $crate::define_split_route!($vis $name, $chunk_id, || $body, setup: |$cx| $setup, fallback: $fallback);
    };
    ($vis:vis $name:ident, $chunk_id:literal, || $body:expr, setup: |$cx:ident| $setup:expr $(,)?) => {
        $vis fn $name() -> $crate::__nativeview_view::AnyView {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                || $body,
                setup: |$cx| $setup
            );
            $crate::view_ui::lazy_route(__nv_split_route_chunk())
        }
    };
    ($vis:vis $name:ident, $chunk_id:literal, || $body:expr, setup: |$cx:ident| $setup:expr, fallback: $fallback:expr $(,)?) => {
        $vis fn $name() -> $crate::__nativeview_view::AnyView {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                || $body,
                setup: |$cx| $setup
            );
            $crate::view_ui::lazy_route_with_fallback(__nv_split_route_chunk(), $fallback)
        }
    };
    // N-arg variants
    ($vis:vis $name:ident, $chunk_id:literal, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr $(,)?) => {
        $vis fn $name($($arg: $arg_ty),+) -> $crate::__nativeview_view::AnyView {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                |$($arg: $arg_ty),+| $body
            );
            $crate::view_ui::lazy_route(__nv_split_route_chunk($($arg),+))
        }
    };
    ($vis:vis $name:ident, $chunk_id:literal, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr, fallback: $fallback:expr $(,)?) => {
        $vis fn $name($($arg: $arg_ty),+) -> $crate::__nativeview_view::AnyView {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                |$($arg: $arg_ty),+| $body
            );
            $crate::view_ui::lazy_route_with_fallback(__nv_split_route_chunk($($arg),+), $fallback)
        }
    };
    ($vis:vis $name:ident, $chunk_id:literal, setup: |$cx:ident| $setup:expr, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr $(,)?) => {
        $crate::define_split_route!($vis $name, $chunk_id, |$($arg: $arg_ty),+| $body, setup: |$cx| $setup);
    };
    ($vis:vis $name:ident, $chunk_id:literal, setup: |$cx:ident| $setup:expr, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr, fallback: $fallback:expr $(,)?) => {
        $crate::define_split_route!($vis $name, $chunk_id, |$($arg: $arg_ty),+| $body, setup: |$cx| $setup, fallback: $fallback);
    };
    ($vis:vis $name:ident, $chunk_id:literal, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr, fallback: $fallback:expr, setup: |$cx:ident| $setup:expr $(,)?) => {
        $crate::define_split_route!($vis $name, $chunk_id, |$($arg: $arg_ty),+| $body, setup: |$cx| $setup, fallback: $fallback);
    };
    ($vis:vis $name:ident, $chunk_id:literal, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr, setup: |$cx:ident| $setup:expr $(,)?) => {
        $vis fn $name($($arg: $arg_ty),+) -> $crate::__nativeview_view::AnyView {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                |$($arg: $arg_ty),+| $body,
                setup: |$cx| $setup
            );
            $crate::view_ui::lazy_route(__nv_split_route_chunk($($arg),+))
        }
    };
    ($vis:vis $name:ident, $chunk_id:literal, |$($arg:ident : $arg_ty:ty),+ $(,)?| $body:expr, setup: |$cx:ident| $setup:expr, fallback: $fallback:expr $(,)?) => {
        $vis fn $name($($arg: $arg_ty),+) -> $crate::__nativeview_view::AnyView {
            $crate::__nativeview_view::define_split_view!(
                __nv_split_route_chunk,
                $chunk_id,
                |$($arg: $arg_ty),+| $body,
                setup: |$cx| $setup
            );
            $crate::view_ui::lazy_route_with_fallback(__nv_split_route_chunk($($arg),+), $fallback)
        }
    };
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_view::{define_split_view, AnyView, ReactiveSurface, Text};

    use crate::{
        define_routes, lazy_route, lazy_route_with_fallback, lazy_route_with_suspense,
        RouteRenderer, RouterProvider, Segment,
    };

    define_routes! {
        enum SplitRoute {
            #[route("/")]
            Home,
            #[route("/settings")]
            Settings,
            #[route("/users/:name")]
            User { name: Segment },
            #[route("/reports")]
            Reports,
        }
    }

    define_split_route!(settings_route, "router_settings", || Text("Settings Split"));
    define_split_route!(
        user_route,
        "router_user",
        |name: Segment| Text(format!("User:{name}")),
        fallback: || Text("Loading user...")
    );
    define_split_route!(
        setup_route,
        "router_setup",
        || Text("Setup Split"),
        setup: |cx| {
            cx.register_backend_extension_once("router_setup_ext", |_| {});
        },
        fallback: || Text("Loading setup...")
    );
    define_split_view!(reports_chunk, "router_reports", || Text("Reports Split"));

    fn surface_texts(surface: &ReactiveSurface) -> Vec<String> {
        let store = surface.store();
        store
            .live_nodes()
            .filter_map(|id| {
                store
                    .try_row::<nativeview_tables::tables::TextContent>(id)
                    .map(|t| t.text().to_owned())
            })
            .collect()
    }

    #[test]
    fn define_split_route_and_lazy_route_helpers_mount_synchronously_on_native() {
        let renderer = RouteRenderer::new(|route: &SplitRoute| match route {
            SplitRoute::Home => AnyView::new(Text("Home")),
            SplitRoute::Settings => settings_route(),
            SplitRoute::User { name } => user_route(name.clone()),
            SplitRoute::Reports => lazy_route_with_suspense(reports_chunk(), || Text("Loading...")),
        });

        for (idx, (route, expected)) in [
            (SplitRoute::Settings, "Settings Split"),
            (SplitRoute::User { name: "Ada".parse().unwrap() }, "User:Ada"),
            (SplitRoute::Reports, "Reports Split"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = renderer.clone();
            let initial = route.clone();
            let mut surface = ReactiveSurface::new(SurfaceId::new(200 + idx as u32, 0), move || {
                let r = r.clone();
                RouterProvider::new(initial.clone(), move |rt: &SplitRoute| r.render(rt))
            });
            let _ = surface.reconcile(FrameId(1));
            let texts = surface_texts(&surface);
            assert!(
                texts.iter().any(|t| t == expected),
                "expected {expected:?} in {texts:?} for route {route:?}"
            );
        }

        // Direct `lazy_route` and `lazy_route_with_fallback` smoke coverage.
        let _ = lazy_route(reports_chunk());
        let _ = lazy_route_with_fallback(reports_chunk(), || Text("Loading..."));

        // `setup: |cx|` in `define_split_route!` records chunk + queues backend extension.
        let mut setup_surface = ReactiveSurface::new(SurfaceId::new(250, 0), setup_route);
        let _ = setup_surface.reconcile(FrameId(1));
        assert!(setup_surface.mounted_split_chunks().contains("router_setup"));
        assert!(setup_surface.has_pending_extensions());
        assert!(surface_texts(&setup_surface).iter().any(|t| t == "Setup Split"));
    }

    define_routes! {
        enum AutoSplitRoute {
            #[route("/", title = "Home")]
            #[view(|| Text("Auto Home"))]
            Home,
            #[route("/download", title = "Download", split = "auto_download")]
            #[view(|| Text("Auto Download"))]
            Download,
            #[route("/benchmarks", title = "Benchmarks", split = "auto_benchmarks")]
            #[view(|| Text("Auto Benchmarks"), setup: |cx| {
                cx.register_backend_extension_once("ext:auto_bench", |_| {});
            })]
            Benchmarks,
            #[route("/docs/:slug", title = "Doc", split = "auto_doc")]
            #[view(|slug| Text(format!("AutoDoc:{slug}")), fallback: || Text("Loading doc..."))]
            Doc { slug: Segment },
            #[route("/teams/:team/:member", title = "Member", split = "auto_member")]
            #[view(
                |member, team| Text(format!("{team}/{member}")),
                setup: |cx| { cx.register_backend_extension_once("ext:auto_member", |_| {}); },
                fallback: || Text("Loading member...")
            )]
            Member { team: Segment, member: Segment },
            #[route("/files/:folder/:file", title = "Folder", split = "auto_folder")]
            #[view(|folder| Text(format!("Folder:{folder}")))]
            Folder { folder: Segment, file: Segment },
        }
    }

    #[test]
    fn define_routes_split_variants_mount_on_frame_0_and_record_their_chunk() {
        use crate::Routable;

        assert_eq!(AutoSplitRoute::Home.split_chunk_id(), None);
        assert_eq!(
            AutoSplitRoute::Download.split_chunk_id(),
            Some("auto_download")
        );
        assert_eq!(
            AutoSplitRoute::Benchmarks.split_chunk_id(),
            Some("auto_benchmarks")
        );
        assert_eq!(
            AutoSplitRoute::Doc { slug: "intro".parse().unwrap() }.split_chunk_id(),
            Some("auto_doc")
        );

        let renderer = AutoSplitRoute::route_renderer();
        for (idx, (uri, expected, expected_chunk, expects_ext)) in [
            ("/", "Auto Home", None, false),
            ("/download", "Auto Download", Some("auto_download"), false),
            ("/benchmarks", "Auto Benchmarks", Some("auto_benchmarks"), true),
            ("/docs/intro", "AutoDoc:intro", Some("auto_doc"), false),
            ("/teams/core/ada", "core/ada", Some("auto_member"), true),
            ("/files/docs/a", "Folder:docs", Some("auto_folder"), false),
        ]
        .into_iter()
        .enumerate()
        {
            let route = AutoSplitRoute::parse_uri(uri).expect("parse route");
            let r = renderer.clone();
            let mut surface = ReactiveSurface::new(SurfaceId::new(300 + idx as u32, 0), move || {
                let r = r.clone();
                RouterProvider::new(route.clone(), move |rt: &AutoSplitRoute| r.render(rt))
            });
            let _ = surface.reconcile(FrameId(1));
            let texts = surface_texts(&surface);
            assert!(
                texts.iter().any(|t| t == expected),
                "expected {expected:?} in {texts:?} for uri {uri}"
            );
            match expected_chunk {
                Some(chunk) => assert!(
                    surface.mounted_split_chunks().contains(chunk),
                    "expected mounted_split_chunks to contain {chunk:?} for uri {uri}; got {:?}",
                    surface.mounted_split_chunks()
                ),
                None => assert!(
                    surface.mounted_split_chunks().is_empty(),
                    "non-split route {uri} must not record split chunks; got {:?}",
                    surface.mounted_split_chunks()
                ),
            }
            assert_eq!(
                surface.has_pending_extensions(),
                expects_ext,
                "unexpected pending extensions state for uri {uri}"
            );
        }
    }
}
