#![cfg(not(target_arch = "wasm32"))]
#![cfg(test)]
//! Native Skia + `DocsSiteModule` integration tests verifying cross-platform scroll-spy,
//! declarative ToC click-to-scroll, and `nativeview-timer` timed copy-reset without any browser glue.

use std::task::Waker;
use std::time::{Duration, Instant};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_skia::SkiaBackend;
use nativeview_docs::DocsViewport;
use nativeview_docs_site::{DocsHost, DocsSiteModule};
use nativeview_engine::{NvApp, StoreBackend, StoreWireReplica, Viewport};
use nativeview_tables::tables::{Accessibility, DebugId};
use nativeview_tables::TestIdExt;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

struct SkiaDocsHarness {
    module: DocsSiteModule,
    replica: StoreWireReplica<SkiaBackend>,
    frame: u64,
}

impl SkiaDocsHarness {
    fn mount_at(route: &str, viewport: DocsViewport) -> Self {
        let mut module = DocsSiteModule::with_host(SurfaceId::ROOT, DocsHost::headless(true));
        let mut state_bytes = b"NVDS".to_vec();
        state_bytes.extend_from_slice(route.as_bytes());
        module.restore_state(&state_bytes);

        let mut skia = SkiaBackend::new();
        skia.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: viewport.width,
                height: viewport.height,
                scale_factor: 1.0,
            },
        );
        let replica =
            StoreWireReplica::new(skia, nativeview_tables::tables::core_realization_order());
        let mut h = Self {
            module,
            replica,
            frame: 0,
        };
        h.commit_and_dispatch_layout();
        // Drain ProgressiveMount frame ticks as a real native host loop does so long articles
        // mount every ToC heading and emit their LayoutEvent::Layout rows.
        for _ in 0..32 {
            if !h.module.tick(h.frame * 16) {
                break;
            }
            h.commit_and_dispatch_layout();
        }
        h
    }

    fn commit_frame(&mut self) {
        self.frame += 1;
        let bytes = self.module.render(FrameId(self.frame));
        if !bytes.is_empty() {
            self.replica
                .submit_nv02_frame(bytes)
                .expect("skia submit_nv02_frame");
        }
    }

    fn commit_and_dispatch_layout(&mut self) {
        self.commit_frame();
        let mut batch = EventBatchBuf::new();
        let (store, changes, backend) = self.replica.parts_mut();
        backend
            .layout_tree_mut()
            .scene_mut()
            .push_changed_layout_events(
                store,
                changes,
                SurfaceId::ROOT,
                TimestampUs(self.frame * 16_000),
                &mut batch,
            );
        if !batch.is_empty() && self.module.dispatch_events(batch.as_validated()) {
            self.commit_frame();
        }
    }

    fn find(&self, test_id: &str) -> NodeId {
        let found = self.module.surface().store().find_by_test_id(test_id);
        assert!(found.is_some(), "missing node '{test_id}'");
        found.expect("checked above")
    }

    fn root_attr(&self, key: &str) -> Option<String> {
        let store = self.module.surface().store();
        let id = self.find("docs-root");
        let list = store.resource::<DataAttrList>(store.try_row::<HtmlDataAttrs>(id)?.entries())?;
        list.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_owned())
    }

    fn label(&self, id: NodeId) -> String {
        let store = self.module.surface().store();
        store
            .try_row::<Accessibility>(id)
            .map(|a11y| a11y.label().to_owned())
            .unwrap_or_default()
    }

    fn press(&mut self, node_id: NodeId) {
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            node_id,
            TimestampUs(self.frame * 16_000),
            8.0,
            8.0,
        );
        let _ = self.module.dispatch_events(batch.as_validated());
        self.commit_and_dispatch_layout();
        let waker = Waker::noop();
        let _ = self.module.poll_work(waker);
    }

    fn scroll_main_to(&mut self, target_y: f32) -> f32 {
        let main_id = self.find("docs-main-scroll");
        let (store, backend) = self.replica.store_and_backend_mut();
        let scene = backend.layout_tree_mut().scene_mut();
        let _ = scene.set_scroll_offset_clamped(store, main_id, 0.0, target_y);
        let actual_y = scene.scroll_offset(main_id).1;
        let mut batch = EventBatchBuf::new();
        scene.push_scroll_events(
            store,
            SurfaceId::ROOT,
            TimestampUs(self.frame * 16_000),
            &[main_id],
            &mut batch,
        );
        assert!(
            !batch.is_empty(),
            "docs-main-scroll must listen to ScrollEvent::Scroll"
        );
        if self.module.dispatch_events(batch.as_validated()) {
            self.commit_frame();
        }
        actual_y
    }

    fn find_first_with_prefix(&self, prefix: &str) -> NodeId {
        let store = self.module.surface().store();
        let mut stack = vec![NodeId::ROOT];
        let mut found = None;
        while let Some(id) = stack.pop() {
            if let Some(dbg) = store.try_row::<DebugId>(id)
                && dbg.test_id().starts_with(prefix)
            {
                found = Some(id);
                break;
            }
            for &c in store.children(id).iter().rev() {
                stack.push(c);
            }
        }
        assert!(found.is_some(), "no node found with test_id prefix '{prefix}'");
        found.expect("checked above")
    }

    fn toc_slugs(&self) -> Vec<String> {
        let store = self.module.surface().store();
        let toc_scroll = self.find("docs-toc-scroll");
        let mut slugs = Vec::new();
        let mut stack = vec![toc_scroll];
        while let Some(id) = stack.pop() {
            if let Some(dbg) = store.try_row::<DebugId>(id)
                && let Some(slug) = dbg.test_id().strip_prefix("docs-toc-")
                && slug != "scroll"
                && slug != "title"
            {
                slugs.push(slug.to_owned());
            }
            for &c in store.children(id).iter().rev() {
                stack.push(c);
            }
        }
        slugs
    }
}

#[test]
fn native_skia_docs_site_supports_scroll_spy_toc_jump_and_timed_copy_reset() {
    let mut h = SkiaDocsHarness::mount_at(
        "/docs/getting-started/quickstart",
        DocsViewport::new(1280.0, 520.0),
    );
    let slugs = h.toc_slugs();
    assert!(
        slugs.len() >= 3,
        "expected >=3 ToC headings on quickstart, got {slugs:?}"
    );
    assert_eq!(h.root_attr("anchor").as_deref(), Some(slugs[0].as_str()));

    let main_id = h.find("docs-main-scroll");
    let heading_count = h
        .module
        .host()
        .state_handle()
        .read_with(|s| s.scroll_spy.heading_count())
        .unwrap_or(0);
    assert_eq!(
        heading_count,
        slugs.len(),
        "Skia LayoutEvent::Layout must register all ToC headings"
    );

    // 1. Clicking a ToC heading updates active anchor AND drives SkiaBackend's scroll offset!
    let target_slug = &slugs[slugs.len() - 1];
    let toc_target = h.find(&format!("docs-toc-{target_slug}"));
    h.press(toc_target);
    assert_eq!(h.root_attr("anchor").as_deref(), Some(target_slug.as_str()));
    let skia_scroll_after_click = h
        .replica
        .backend()
        .layout_tree()
        .scene()
        .scroll_offset(main_id)
        .1;
    assert!(
        skia_scroll_after_click > 0.0,
        "ToC click must scroll Skia docs-main-scroll (>0), got {skia_scroll_after_click}"
    );

    // 2. Manual scroll back to 0 in Skia updates active anchor back to first heading via Rust
    //    scroll-spy without fighting scroll offset.
    let actual_y = h.scroll_main_to(0.0);
    assert_eq!(actual_y, 0.0);
    assert_eq!(h.root_attr("anchor").as_deref(), Some(slugs[0].as_str()));
    assert_eq!(
        h.replica
            .backend()
            .layout_tree()
            .scene()
            .scroll_offset(main_id)
            .1,
        0.0,
        "scroll-spy must never fight manual Skia scroll position"
    );

    // 3. Scrolling to bottom in Skia activates the final ToC heading.
    let _ = h.scroll_main_to(100_000.0);
    assert_eq!(
        h.root_attr("anchor").as_deref(),
        Some(slugs.last().unwrap().as_str())
    );

    // 4. Clicking Copy on a real code block switches its label to "Copied to clipboard" and auto-resets via
    //    `DocsSiteModule::poll_work` after ~2s (nativeview-timer, zero browser glue).
    let copy_btn = h.find_first_with_prefix("docs-code-copy-");
    assert_eq!(h.label(copy_btn), "Copy code to clipboard");
    h.press(copy_btn);
    assert_eq!(h.label(copy_btn), "Copied to clipboard");

    let deadline = Instant::now() + Duration::from_millis(2800);
    let waker = Waker::noop();
    let mut reset = false;
    while Instant::now() < deadline {
        if h.module.poll_work(waker) {
            h.commit_frame();
            if h.label(copy_btn) == "Copy code to clipboard" {
                reset = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        reset,
        "native DocsSiteModule::poll_work must auto-reset Copy button after ~2s"
    );
}

#[test]
fn ios_dynamic_island_safe_area_survives_mobile_measure_rebuild_and_clears_navbar() {
    use nativeview_abi::{
        NvHostEventBatchBuilder, NvSizeConstraints, NV_EVENT_WINDOW_SAFE_AREA_INSETS,
        SERVICE_WINDOW,
    };

    let mut module = DocsSiteModule::with_host(SurfaceId::ROOT, DocsHost::headless(true));
    let mut state_bytes = b"NVDS".to_vec();
    state_bytes.extend_from_slice(b"/docs/guides/ui-components");
    module.restore_state(&state_bytes);

    // 1. iOS host pushes Dynamic Island portrait safe-area insets (top=59, bottom=34) BEFORE
    //    `measure(390, 844)` triggers `desktop -> mobile` `rebuild_surface()`.
    let mut payload = [0u8; 16];
    payload[0..4].copy_from_slice(&59.0f32.to_le_bytes());
    payload[8..12].copy_from_slice(&34.0f32.to_le_bytes());
    let mut host_batch = NvHostEventBatchBuilder::with_capacity(64);
    host_batch
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &payload)
        .expect("push safe area");
    let _ = module.dispatch_host_events(&host_batch.into_bytes());

    // 2. Mobile iOS viewport measure triggers `rebuild_surface()`; `SafeAreaInsets` must survive!
    let _ = module.measure(NvSizeConstraints {
        min_w: 390.0,
        max_w: 390.0,
        min_h: 844.0,
        max_h: 844.0,
    });

    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 390.0,
            height: 844.0,
            scale_factor: 1.0,
        },
    );
    let mut replica =
        StoreWireReplica::new(skia, nativeview_tables::tables::core_realization_order());
    let bytes = module.render(FrameId(1));
    replica
        .submit_nv02_frame(bytes)
        .expect("skia submit_nv02_frame");

    let nav_id = module
        .surface()
        .store()
        .find_by_test_id("docs-navbar")
        .expect("docs-navbar");
    let menu_btn_id = module
        .surface()
        .store()
        .find_by_test_id("docs-mobile-menu-toggle")
        .expect("docs-mobile-menu-toggle");
    let theme_id = module
        .surface()
        .store()
        .find_by_test_id("docs-theme-toggle")
        .expect("docs-theme-toggle");

    let store = replica.store();
    let scene = replica.backend().layout_tree().scene();
    let nav_rect = scene.visual_rect_of(store, nav_id).expect("nav visual_rect_of");
    let menu_rect = scene
        .visual_rect_of(store, menu_btn_id)
        .expect("menu btn visual_rect_of");
    let theme_rect = scene
        .visual_rect_of(store, theme_id)
        .expect("theme mode visual_rect_of");

    // Navbar bleeds smoothly to y=0 behind the Dynamic Island, while its interactive controls
    // (`Menu`, `NV`, theme buttons) sit cleanly below y=59pt.
    assert!(
        nav_rect.y <= 0.5,
        "docs-navbar background must bleed to y=0, got y={}",
        nav_rect.y
    );
    assert!(
        nav_rect.height >= nativeview_docs::tokens::NAVBAR_HEIGHT + 59.0 - 0.5,
        "docs-navbar height must expand to cover Dynamic Island + bar height, got h={}",
        nav_rect.height
    );
    assert!(
        menu_rect.y >= 59.0,
        "Menu button must clear Dynamic Island (y >= 59pt), got y={}",
        menu_rect.y
    );
    assert!(
        theme_rect.y >= 59.0,
        "Theme switcher must clear Dynamic Island (y >= 59pt), got y={}",
        theme_rect.y
    );
}

#[test]
fn set_props_skips_same_route_and_navigates_in_place_without_surface_rebuild() {
    use nativeview_abi::{NvMapEntry, NvPropsRef, NvValue};
    use nativeview_tables::tables::{Display, Layout};

    let set_route = |module: &mut DocsSiteModule, route: &str| {
        let entries = [NvMapEntry::new("route", NvValue::from_str(route))];
        // SAFETY: `entries` outlives the synchronous `set_props` call.
        module.set_props(unsafe { NvPropsRef::from_slice(&entries) })
    };

    let mut module = DocsSiteModule::with_host(SurfaceId::ROOT, DocsHost::headless(true));
    let _ = module.render(FrameId(1));
    let root_id = module
        .surface()
        .store()
        .find_by_test_id("docs-root")
        .expect("docs-root mounted");

    // Startup prime_initial_frame sends {"route": "/"} right after create(): must early-out
    // with zero rebuild.
    assert!(
        !set_route(&mut module, "/"),
        "set_props with unchanged route must return false and skip rebuild"
    );
    assert_eq!(
        module.surface().store().find_by_test_id("docs-root"),
        Some(root_id),
        "docs-root NodeId must be preserved on no-op set_props"
    );

    // Navigating to /docs/getting-started/quickstart must navigate in place via DocsStateHandle
    // without rebuilding the ReactiveSurface.
    let t_nav = Instant::now();
    assert!(
        set_route(&mut module, "/docs/getting-started/quickstart"),
        "set_props to new route must return true"
    );
    let _ = module.render(FrameId(2));
    let nav_quickstart_ms = t_nav.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        module.surface().store().find_by_test_id("docs-root"),
        Some(root_id),
        "docs-root NodeId must be preserved on in-place route navigation"
    );
    let qs_nodes = module.surface().store().live_nodes().count();
    let qs_effects = module
        .surface()
        .runtime()
        .devtools_graph_snapshot()
        .effects
        .len();
    let qs_data_attrs = module
        .surface()
        .store()
        .live_nodes()
        .filter(|&id| module.surface().store().has::<HtmlDataAttrs>(id))
        .count();
    let sidebar_id = module
        .surface()
        .store()
        .find_by_test_id("docs-sidebar-desktop")
        .expect("desktop sidebar mounted");

    // Navigating into /docs/modules (collapsed sidebar by default) must keep docs-sidebar-desktop
    // mounted with Display::None instead of unmounting 50+ sidebar rows.
    let t_mod = Instant::now();
    assert!(set_route(&mut module, "/docs/modules"));
    let _ = module.render(FrameId(3));
    let nav_modules_ms = t_mod.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        module.surface().store().find_by_test_id("docs-sidebar-desktop"),
        Some(sidebar_id),
        "desktop sidebar must stay mounted on /docs/modules"
    );
    assert_eq!(
        module
            .surface()
            .store()
            .try_row::<Layout>(sidebar_id)
            .map(|l| l.display()),
        Some(Display::None),
        "desktop sidebar must hide via Display::None on /docs/modules"
    );

    // Navigating back to /docs/getting-started/quickstart reuses the exact same mounted sidebar.
    let t_back = Instant::now();
    assert!(set_route(&mut module, "/docs/getting-started/quickstart"));
    let _ = module.render(FrameId(4));
    let nav_back_ms = t_back.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        module.surface().store().find_by_test_id("docs-sidebar-desktop"),
        Some(sidebar_id),
        "desktop sidebar must be reused on return to quickstart"
    );
    assert_ne!(
        module
            .surface()
            .store()
            .try_row::<Layout>(sidebar_id)
            .map(|l| l.display()),
        Some(Display::None),
        "desktop sidebar must be visible again on quickstart"
    );
    let back_effects = module
        .surface()
        .runtime()
        .devtools_graph_snapshot()
        .effects
        .len();

    eprintln!(
        "[perf/docs_site] quickstart: live_nodes={qs_nodes} live_effects={qs_effects} html_data_attrs={qs_data_attrs} nav_ms={nav_quickstart_ms:.2} | ->modules_ms={nav_modules_ms:.2} | ->quickstart_ms={nav_back_ms:.2} back_effects={back_effects}"
    );

    #[cfg(not(feature = "web"))]
    assert!(
        qs_data_attrs <= 1,
        "non-web docs-site build must emit 0 markdown/docs HtmlDataAttrs rows (got {qs_data_attrs})"
    );
}
