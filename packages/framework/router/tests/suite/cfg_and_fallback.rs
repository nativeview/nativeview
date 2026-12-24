//! Tests for `define_routes!` `#[cfg(...)]` attribute propagation and unmatched deep-link fallback.

#![deny(warnings)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_host_services::ServiceSlots;
use nativeview_linking::{LinkingService, MemoryLinking};
use nativeview_router::Segment;
use nativeview_router::{
    define_routes, DeepLinkConfig, DeepLinkError, Routable, RouterProvider, UnmatchedDeepLink,
};
use nativeview_view::{ReactiveSurface, Text};

define_routes! {
    /// App route enum mixing `#[cfg(all())]` and `#[cfg(any())]` before and after `#[route(...)]`.
    pub enum ClipAwareRoute {
        #[route("/", title = "Home")]
        Home,

        /// Compiled-in variant with `#[cfg(all())]` BEFORE `#[route(...)]`.
        #[cfg(all())]
        #[route("/clip/:code", title = "Clip Item")]
        ClipItem {
            code: Segment,
            #[query]
            source: Option<String>,
        },

        /// Compiled-out unit variant with `#[cfg(any())]` BEFORE `#[route(...)]`.
        #[cfg(any())]
        #[route("/settings", title = "Settings")]
        Settings,

        /// Compiled-out struct variant with `#[cfg(any())]` AFTER `#[route(...)]`.
        #[route("/admin/:id", title = "Admin")]
        #[cfg(any())]
        Admin {
            id: u64,
            #[query("tab")]
            tab: Option<String>,
            #[fragment]
            section: Option<String>,
        },

        /// Fallback screen for full-app links opened inside an App Clip.
        #[route("/open-full-app", title = "Open in Full App")]
        #[cfg(all())]
        OpenInFullApp {
            #[query]
            url: String,
        },
    }
}

define_routes! {
    /// Enum where every variant is compiled out via `#[cfg(any())]` (must compile with zero warnings).
    #[allow(dead_code)]
    enum AllCompiledOutRoute {
        #[cfg(any())]
        #[route("/gone", title = "Gone")]
        Gone,
    }
}

#[test]
fn define_routes_propagates_cfg_before_and_after_route_attr() {
    assert_eq!(ClipAwareRoute::parse_uri("/"), Some(ClipAwareRoute::Home));
    assert_eq!(ClipAwareRoute::Home.to_path(), "/");
    assert_eq!(ClipAwareRoute::Home.title(), Some("Home"));
    assert_eq!(ClipAwareRoute::Home.route_pattern(), Some("/"));

    let parsed = ClipAwareRoute::parse_uri("/clip/abc?source=nfc").expect("compiled-in variant");
    assert_eq!(
        parsed,
        ClipAwareRoute::ClipItem {
            code: "abc".parse().unwrap(),
            source: Some("nfc".into()),
        }
    );
    assert_eq!(parsed.to_path(), "/clip/abc?source=nfc");
    assert_eq!(parsed.title(), Some("Clip Item"));
    assert_eq!(parsed.route_pattern(), Some("/clip/:code"));

    // Compiled-out `#[cfg(any())]` variants must not match any URI.
    assert_eq!(ClipAwareRoute::parse_uri("/settings"), None);
    assert_eq!(ClipAwareRoute::parse_uri("/admin/42?tab=users#top"), None);

    // All-compiled-out enum compiles cleanly and returns None for every URI.
    assert_eq!(AllCompiledOutRoute::parse_uri("/gone"), None);
}

#[test]
fn deep_link_config_match_uri_or_else_handles_matched_and_compiled_out_routes() {
    let cfg = DeepLinkConfig::new().with_universal_host("example.com");

    // Matched route never invokes fallback.
    let mut fallback_called = false;
    let matched = cfg.match_uri_or_else::<ClipAwareRoute>(
        "https://example.com/clip/qr42?source=qr",
        |_| {
            fallback_called = true;
            None
        },
    );
    assert!(!fallback_called);
    assert_eq!(
        matched,
        Some(ClipAwareRoute::ClipItem {
            code: "qr42".parse().unwrap(),
            source: Some("qr".into()),
        })
    );

    // Compiled-out route `/admin/99` falls through to `on_unmatched` with `UnmatchedRoute`.
    let mut seen: Option<UnmatchedDeepLink> = None;
    let fallback = cfg.match_uri_or_else::<ClipAwareRoute>(
        "https://example.com/admin/99?tab=billing",
        |unmatched| {
            seen = Some(unmatched.clone());
            unmatched.unmatched_path().map(|_| ClipAwareRoute::OpenInFullApp {
                url: unmatched.raw_uri.clone(),
            })
        },
    );
    let seen = seen.expect("unmatched callback invoked");
    assert_eq!(seen.raw_uri, "https://example.com/admin/99?tab=billing");
    assert_eq!(seen.unmatched_path(), Some("/admin/99"));
    assert_eq!(seen.error, DeepLinkError::UnmatchedRoute("/admin/99".into()));
    assert_eq!(
        fallback,
        Some(ClipAwareRoute::OpenInFullApp {
            url: "https://example.com/admin/99?tab=billing".into(),
        })
    );

    // Unsupported host passes `DeepLinkError::UnsupportedHost` and `unmatched_path() == None`.
    let rejected = cfg.match_uri_or_else::<ClipAwareRoute>("https://evil.example/admin/99", |u| {
        assert!(matches!(u.error, DeepLinkError::UnsupportedHost(_)));
        assert_eq!(u.unmatched_path(), None);
        None
    });
    assert_eq!(rejected, None);
}

#[test]
fn router_provider_on_unmatched_deep_link_navigates_and_supports_side_effect_only() {
    // 1. Returning `Some(fallback)` navigates to the "Open in Full App" screen.
    let mem = Arc::new(MemoryLinking::new());
    mem.enqueue_url("https://example.com/settings")
        .expect("enqueue compiled-out route");
    let slots = Arc::new(
        ServiceSlots::builder()
            .set_value(LinkingService::new(Arc::clone(&mem)))
            .build(),
    );
    let cfg = DeepLinkConfig::new().with_universal_host("example.com");

    let observed_route: Rc<RefCell<Option<ClipAwareRoute>>> = Rc::new(RefCell::new(None));
    let observed_unmatched: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let route_sink = Rc::clone(&observed_route);
    let unmatched_sink = Rc::clone(&observed_unmatched);
    let cfg_clone = cfg.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::new(90, 0), move || {
        let route_sink = Rc::clone(&route_sink);
        let unmatched_sink = Rc::clone(&unmatched_sink);
        RouterProvider::new(ClipAwareRoute::Home, move |route: &ClipAwareRoute| {
            *route_sink.borrow_mut() = Some(route.clone());
            Text(route.to_path())
        })
        .with_deep_links(cfg_clone.clone())
        .with_service_slots(Arc::clone(&slots))
        .on_unmatched_deep_link(move |unmatched| {
            unmatched_sink.borrow_mut().push(unmatched.raw_uri.clone());
            unmatched.unmatched_path().map(|_| ClipAwareRoute::OpenInFullApp {
                url: unmatched.raw_uri.clone(),
            })
        })
    });
    let _ = surface.reconcile(FrameId(1));

    assert_eq!(
        observed_unmatched.borrow().as_slice(),
        &["https://example.com/settings".to_owned()]
    );
    assert_eq!(
        *observed_route.borrow(),
        Some(ClipAwareRoute::OpenInFullApp {
            url: "https://example.com/settings".into(),
        })
    );

    // 2. Returning `None` invokes the handler (e.g. to trigger `present_app_clip_overlay`)
    //    without changing the active route.
    let mem2 = Arc::new(MemoryLinking::new());
    mem2.enqueue_url("https://example.com/admin/7")
        .expect("enqueue compiled-out struct route");
    let slots2 = Arc::new(
        ServiceSlots::builder()
            .set_value(LinkingService::new(Arc::clone(&mem2)))
            .build(),
    );
    let route_sink2: Rc<RefCell<Option<ClipAwareRoute>>> = Rc::new(RefCell::new(None));
    let seen_paths: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let r2 = Rc::clone(&route_sink2);
    let p2 = Rc::clone(&seen_paths);

    let mut surface2 = ReactiveSurface::new(SurfaceId::new(91, 0), move || {
        let r2 = Rc::clone(&r2);
        let p2 = Rc::clone(&p2);
        RouterProvider::new(ClipAwareRoute::Home, move |route: &ClipAwareRoute| {
            *r2.borrow_mut() = Some(route.clone());
            Text(route.to_path())
        })
        .with_deep_links(cfg.clone())
        .with_service_slots(Arc::clone(&slots2))
        .on_unmatched_deep_link(move |unmatched| {
            p2.borrow_mut()
                .push(unmatched.unmatched_path().map(str::to_owned));
            None
        })
    });
    let _ = surface2.reconcile(FrameId(1));

    assert_eq!(seen_paths.borrow().as_slice(), &[Some("/admin/7".to_owned())]);
    assert_eq!(*route_sink2.borrow(), Some(ClipAwareRoute::Home));
}

define_routes! {
    /// Enum with a `#[deprecated]` variant and an empty struct variant under `#![deny(warnings)]`.
    pub enum DeprecatedAndEmptyStructRoute {
        #[route("/", title = "Home")]
        Home,

        #[deprecated(note = "use NewPage instead")]
        #[route("/legacy", title = "Legacy")]
        Legacy,

        #[deprecated(note = "use NewItem instead")]
        #[route("/legacy/:id", title = "Legacy Item")]
        LegacyItem { id: u64 },

        #[route("/empty-struct", title = "Empty Struct")]
        EmptyStruct {},
    }
}

#[test]
#[allow(deprecated)]
fn define_routes_allows_deprecated_variants_and_preserves_empty_struct_variants() {
    assert_eq!(
        DeprecatedAndEmptyStructRoute::parse_uri("/legacy"),
        Some(DeprecatedAndEmptyStructRoute::Legacy)
    );
    assert_eq!(DeprecatedAndEmptyStructRoute::Legacy.to_path(), "/legacy");
    assert_eq!(DeprecatedAndEmptyStructRoute::Legacy.title(), Some("Legacy"));
    assert_eq!(
        DeprecatedAndEmptyStructRoute::parse_uri("/legacy/7"),
        Some(DeprecatedAndEmptyStructRoute::LegacyItem { id: 7 })
    );
    assert_eq!(
        DeprecatedAndEmptyStructRoute::LegacyItem { id: 7 }.to_path(),
        "/legacy/7"
    );

    // Empty struct variant `EmptyStruct {}` must remain a struct variant, not a unit variant.
    let empty = DeprecatedAndEmptyStructRoute::EmptyStruct {};
    assert_eq!(
        DeprecatedAndEmptyStructRoute::parse_uri("/empty-struct"),
        Some(empty.clone())
    );
    assert_eq!(empty.to_path(), "/empty-struct");
    assert_eq!(empty.title(), Some("Empty Struct"));
    assert_eq!(empty.route_pattern(), Some("/empty-struct"));
}

define_routes! {
    /// 50-variant enum with doc comments, `#[cfg]`, and struct fields to verify compilation
    /// under Rust's default `recursion_limit = 128`.
    #[allow(dead_code)]
    pub enum LargeRouteTable {
        /// Route 01.
        #[cfg(all())]
        #[route("/r01", title = "R01")]
        R01,
        /// Route 02.
        #[cfg(all())]
        #[route("/r02/:id", title = "R02")]
        R02 { id: u64, #[query] tab: Option<String> },
        /// Route 03.
        #[cfg(all())]
        #[route("/r03", title = "R03")]
        R03,
        /// Route 04.
        #[cfg(all())]
        #[route("/r04/:id", title = "R04")]
        R04 { id: u64 },
        /// Route 05.
        #[cfg(all())]
        #[route("/r05", title = "R05")]
        R05,
        /// Route 06.
        #[cfg(all())]
        #[route("/r06/:id", title = "R06")]
        R06 { id: u64, #[query] sort: Option<String> },
        /// Route 07.
        #[cfg(all())]
        #[route("/r07", title = "R07")]
        R07,
        /// Route 08.
        #[cfg(all())]
        #[route("/r08/:id", title = "R08")]
        R08 { id: u64 },
        /// Route 09.
        #[cfg(all())]
        #[route("/r09", title = "R09")]
        R09,
        /// Route 10.
        #[cfg(all())]
        #[route("/r10/:id", title = "R10")]
        R10 { id: u64, #[fragment] hash: Option<String> },
        /// Route 11.
        #[cfg(all())]
        #[route("/r11", title = "R11")]
        R11,
        /// Route 12.
        #[cfg(all())]
        #[route("/r12/:id", title = "R12")]
        R12 { id: u64 },
        /// Route 13.
        #[cfg(all())]
        #[route("/r13", title = "R13")]
        R13,
        /// Route 14.
        #[cfg(all())]
        #[route("/r14/:id", title = "R14")]
        R14 { id: u64 },
        /// Route 15.
        #[cfg(all())]
        #[route("/r15", title = "R15")]
        R15,
        /// Route 16.
        #[cfg(all())]
        #[route("/r16/:id", title = "R16")]
        R16 { id: u64 },
        /// Route 17.
        #[cfg(all())]
        #[route("/r17", title = "R17")]
        R17,
        /// Route 18.
        #[cfg(all())]
        #[route("/r18/:id", title = "R18")]
        R18 { id: u64 },
        /// Route 19.
        #[cfg(all())]
        #[route("/r19", title = "R19")]
        R19,
        /// Route 20.
        #[cfg(all())]
        #[route("/r20/:id", title = "R20")]
        R20 { id: u64 },
        /// Route 21.
        #[cfg(all())]
        #[route("/r21", title = "R21")]
        R21,
        /// Route 22.
        #[cfg(all())]
        #[route("/r22/:id", title = "R22")]
        R22 { id: u64 },
        /// Route 23.
        #[cfg(all())]
        #[route("/r23", title = "R23")]
        R23,
        /// Route 24.
        #[cfg(all())]
        #[route("/r24/:id", title = "R24")]
        R24 { id: u64 },
        /// Route 25.
        #[cfg(any())]
        #[route("/r25", title = "R25")]
        R25,
        /// Route 26.
        #[cfg(all())]
        #[route("/r26/:id", title = "R26")]
        R26 { id: u64 },
        /// Route 27.
        #[cfg(all())]
        #[route("/r27", title = "R27")]
        R27,
        /// Route 28.
        #[cfg(all())]
        #[route("/r28/:id", title = "R28")]
        R28 { id: u64 },
        /// Route 29.
        #[cfg(all())]
        #[route("/r29", title = "R29")]
        R29,
        /// Route 30.
        #[cfg(all())]
        #[route("/r30/:id", title = "R30")]
        R30 { id: u64 },
        /// Route 31.
        #[cfg(all())]
        #[route("/r31", title = "R31")]
        R31,
        /// Route 32.
        #[cfg(all())]
        #[route("/r32/:id", title = "R32")]
        R32 { id: u64 },
        /// Route 33.
        #[cfg(all())]
        #[route("/r33", title = "R33")]
        R33,
        /// Route 34.
        #[cfg(all())]
        #[route("/r34/:id", title = "R34")]
        R34 { id: u64 },
        /// Route 35.
        #[cfg(all())]
        #[route("/r35", title = "R35")]
        R35,
        /// Route 36.
        #[cfg(all())]
        #[route("/r36/:id", title = "R36")]
        R36 { id: u64 },
        /// Route 37.
        #[cfg(all())]
        #[route("/r37", title = "R37")]
        R37,
        /// Route 38.
        #[cfg(all())]
        #[route("/r38/:id", title = "R38")]
        R38 { id: u64 },
        /// Route 39.
        #[cfg(all())]
        #[route("/r39", title = "R39")]
        R39,
        /// Route 40.
        #[cfg(all())]
        #[route("/r40/:id", title = "R40")]
        R40 { id: u64 },
        /// Route 41.
        #[cfg(all())]
        #[route("/r41", title = "R41")]
        R41,
        /// Route 42.
        #[cfg(all())]
        #[route("/r42/:id", title = "R42")]
        R42 { id: u64 },
        /// Route 43.
        #[cfg(all())]
        #[route("/r43", title = "R43")]
        R43,
        /// Route 44.
        #[cfg(all())]
        #[route("/r44/:id", title = "R44")]
        R44 { id: u64 },
        /// Route 45.
        #[cfg(all())]
        #[route("/r45", title = "R45")]
        R45,
        /// Route 46.
        #[cfg(all())]
        #[route("/r46/:id", title = "R46")]
        R46 { id: u64 },
        /// Route 47.
        #[cfg(all())]
        #[route("/r47", title = "R47")]
        R47,
        /// Route 48.
        #[cfg(all())]
        #[route("/r48/:id", title = "R48")]
        R48 { id: u64 },
        /// Route 49.
        #[cfg(all())]
        #[route("/r49", title = "R49")]
        R49,
        /// Route 50.
        #[cfg(all())]
        #[route("/r50/:id", title = "R50")]
        R50 { id: u64, #[query("q")] q: Option<String> },
    }
}

#[test]
fn define_routes_compiles_50_variant_enum_under_default_recursion_limit() {
    assert_eq!(LargeRouteTable::parse_uri("/r01"), Some(LargeRouteTable::R01));
    assert_eq!(LargeRouteTable::parse_uri("/r25"), None);
    let last = LargeRouteTable::parse_uri("/r50/99?q=hi").expect("parse 50th variant");
    assert_eq!(
        last,
        LargeRouteTable::R50 {
            id: 99,
            q: Some("hi".into()),
        }
    );
    assert_eq!(last.to_path(), "/r50/99?q=hi");
    assert_eq!(last.title(), Some("R50"));
    assert_eq!(last.route_pattern(), Some("/r50/:id"));
}
