//! Cross-platform integration tests for `nativeview-docs` Rust scroll-spy, programmatic ToC jump
//! suppression, bottom-of-page clamp, and `nativeview-timer` timed copy-reset (including rapid
//! re-copy generation cancellation, route-change cancellation, and unmount cleanup).

use std::sync::Arc;
use std::task::Waker;
use std::time::{Duration, Instant};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_clipboard::{ClipboardService, MemoryClipboard};
use nativeview_docs::{
    create_docs_surface_with_state, default_component_registry, DocsAppState, DocsHostServices,
    DocsRoute, DocsSiteConfig, DocsStateHandle, DocsViewport, PlaygroundRegistry,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_host_services::ServiceSlots;
use nativeview_mdx::{compile_site_with_validation, CompileOptions, SiteSource};
use nativeview_tables::tables::Scroll;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

fn multi_heading_source() -> SiteSource {
    let mut src = SiteSource::new();
    src.insert(
        "_meta.toml",
        r#"
index = "Long Guide"
other = "Other Page"
"#,
    );
    src.insert(
        "index.mdx",
        r#"---
title: "Long Guide"
description: "Multi-section guide with code blocks."
---

## Overview

Paragraph one explaining the overview in enough detail to give vertical height.

```rust
fn alpha() -> u32 {
    42
}
```

## Architecture

Paragraph two explaining architecture with multiple lines of text.

Paragraph two continuation with more content so the section spans vertically.

```rust
fn beta() -> &'static str {
    "second-block"
}
```

## API Reference

Paragraph three detailing the API surface and parameters.

Paragraph three continuation.

## Trailing FAQ

Short final section at the bottom of the document.
"#,
    );
    src.insert(
        "other.mdx",
        r#"---
title: "Other Page"
description: "Second route for navigation tests."
---

## Second Route Section

Content on the second page.
"#,
    );
    src
}

struct DocsHarness {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    handle: DocsStateHandle,
    services: DocsHostServices,
    frame: u64,
}

impl DocsHarness {
    fn mount(copy_reset_ms: u32, viewport: DocsViewport) -> Self {
        let src = multi_heading_source();
        let registry = default_component_registry();
        let (site, diags) =
            compile_site_with_validation(&src, &CompileOptions::default(), &registry);
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:#?}");

        let handle = DocsStateHandle::new();
        let slots = ServiceSlots::builder()
            .set_value(ClipboardService::new(Arc::new(MemoryClipboard::new())))
            .build();
        let services = DocsHostServices::from_slots(slots);
        let config = DocsSiteConfig::new("Test Docs")
            .with_copy_reset_ms(copy_reset_ms)
            .with_state_handle(handle.clone());
        let initial = DocsAppState::new(
            config,
            Arc::new(site),
            Arc::new(PlaygroundRegistry::new()),
            services.clone(),
            DocsRoute::new("/"),
            viewport,
        );
        let surface = create_docs_surface_with_state(SurfaceId::ROOT, initial);
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: viewport.width,
                height: viewport.height,
                scale_factor: 1.0,
            },
        );
        let mut h = Self {
            surface,
            backend,
            handle,
            services,
            frame: 0,
        };
        h.commit_and_drain_layout();
        h
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.surface
            .commit_to(FrameId(self.frame), &mut self.backend)
            .expect("headless commit_to");
    }

    fn commit_and_drain_layout(&mut self) {
        self.commit();
        let mut drained = EventBatchBuf::new();
        self.backend.drain_events(&mut drained);
        if !drained.is_empty() && self.surface.dispatch_events(drained.as_validated()) {
            self.commit();
        }
    }

    fn find(&self, test_id: &str) -> NodeId {
        let found = self.surface.store().find_by_test_id(test_id);
        assert!(found.is_some(), "missing node '{test_id}'");
        found.expect("checked above")
    }

    fn root_attr(&self, key: &str) -> Option<String> {
        let store = self.surface.store();
        let id = self.find("docs-root");
        let list = store.resource::<DataAttrList>(store.try_row::<HtmlDataAttrs>(id)?.entries())?;
        list.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_owned())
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
        let _ = self.surface.dispatch_events(batch.as_validated());
        self.commit_and_drain_layout();
        self.poll_once();
    }

    fn scroll_main(&mut self, y: f32, content_h: f32) {
        let main_id = self.find("docs-main-scroll");
        let mut batch = EventBatchBuf::new();
        batch.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: main_id, timestamp: TimestampUs(self.frame * 16_000), x: 0.0, y, content_width: 820.0, content_height: content_h });
        if self.surface.dispatch_events(batch.as_validated()) {
            self.commit();
        }
    }

    fn poll_once(&mut self) -> bool {
        let waker = Waker::noop();
        let mut progressed = false;
        while self.surface.poll_work(waker) {
            progressed = true;
            self.commit();
        }
        progressed
    }

    fn advance_real_time(&mut self, ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            let _ = self.poll_once();
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        let _ = self.poll_once();
    }

    /// Runs until `done` or for 10 s: a timer can fire late on a busy machine, never early.
    fn wait_until(&mut self, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) && Instant::now() < deadline {
            self.advance_real_time(5);
        }
    }

    fn all_copy_buttons(&self) -> Vec<NodeId> {
        let store = self.surface.store();
        let mut out = Vec::new();
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if let Some(dbg) = store.try_row::<nativeview_tables::tables::DebugId>(id)
                && dbg.test_id().starts_with("docs-code-copy-")
            {
                out.push(id);
            }
            for &c in store.children(id).iter().rev() {
                stack.push(c);
            }
        }
        out
    }
}

#[test]
fn timed_copy_reset_cancels_on_rapid_recopy_route_change_and_unmount() {
    let mut h = DocsHarness::mount(700, DocsViewport::desktop_default());
    let copy_btns = h.all_copy_buttons();
    assert_eq!(copy_btns.len(), 2, "expected 2 code-block copy buttons");

    let copy_label = |h: &DocsHarness, id: NodeId| {
        h.surface
            .store()
            .try_row::<nativeview_tables::tables::Accessibility>(id)
            .map(|a| a.label().to_owned())
            .unwrap_or_default()
    };

    // 1. Click Copy on first code block -> switches to "Copied to clipboard" and writes clipboard.
    assert_eq!(copy_label(&h, copy_btns[0]), "Copy code to clipboard");
    h.press(copy_btns[0]);
    assert_eq!(copy_label(&h, copy_btns[0]), "Copied to clipboard");
    assert_eq!(copy_label(&h, copy_btns[1]), "Copy code to clipboard");
    let clip = h
        .services
        .clipboard()
        .expect("clipboard")
        .read_text()
        .expect("read_text");
    assert!(clip.as_deref().is_some_and(|t| t.contains("fn alpha()")));

    // 2. Rapid re-copy on second block before first timer expires (at ~350ms):
    //    first timer MUST NOT prematurely clear the second copy!
    h.advance_real_time(350);
    assert_eq!(copy_label(&h, copy_btns[0]), "Copied to clipboard");
    h.press(copy_btns[1]);
    assert_eq!(copy_label(&h, copy_btns[0]), "Copy code to clipboard");
    assert_eq!(copy_label(&h, copy_btns[1]), "Copied to clipboard");

    // Wait 450ms (past the 700ms deadline of timer #1, 250ms before that of timer #2):
    // block #2 MUST still show "Copied to clipboard"!
    h.advance_real_time(450);
    assert_eq!(
        copy_label(&h, copy_btns[1]),
        "Copied to clipboard",
        "stale timer #1 must not prematurely clear newer copy #2"
    );

    // Timer #2 expires and resets automatically!
    h.wait_until(|h| copy_label(h, copy_btns[1]) == "Copy code to clipboard");
    assert_eq!(
        copy_label(&h, copy_btns[1]),
        "Copy code to clipboard",
        "timer #2 must auto-reset label back to Copy code to clipboard"
    );
    assert_eq!(
        h.handle.read_with(|s| s.copied_code_key.clone()),
        Some(None)
    );

    // 3. Route change while timer is armed immediately clears copied_code_key and cancels timer.
    h.press(copy_btns[0]);
    assert_eq!(copy_label(&h, copy_btns[0]), "Copied to clipboard");
    let other_nav = h.find("docs-nav-other");
    h.press(other_nav);
    assert_eq!(
        h.handle.read_with(|s| s.copied_code_key.clone()),
        Some(None)
    );
    h.advance_real_time(800);
    assert_eq!(
        h.handle.read_with(|s| s.copied_code_key.clone()),
        Some(None)
    );

    // 4. Unmounting surface with an armed copy timer drops cleanly with zero panics/leaks.
    let mut h2 = DocsHarness::mount(50, DocsViewport::desktop_default());
    let btn = h2.all_copy_buttons()[0];
    h2.press(btn);
    assert_eq!(copy_label(&h2, btn), "Copied to clipboard");
    let handle2 = h2.handle.clone();
    drop(h2);
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        handle2.read_with(|_| ()).is_none(),
        "handle must unbind on unmount"
    );
}

#[test]
fn headless_scroll_spy_tracks_headings_programmatic_jump_and_bottom_clamp() {
    // Use a short viewport (height=360) so our multi-heading page clearly overflows vertically.
    let mut h = DocsHarness::mount(2000, DocsViewport::new(1280.0, 360.0));

    // LayoutEvent::Layout drained from HeadlessBackend populated heading offsets automatically!
    let (heading_count, vp_h) = h
        .handle
        .read_with(|s| (s.scroll_spy.heading_count(), s.scroll_spy.viewport_height()))
        .expect("mounted state");
    assert_eq!(heading_count, 4, "all 4 H2 headings must report layout");
    assert!(vp_h > 100.0 && vp_h <= 360.0, "main scroll viewport height={vp_h}");
    assert_eq!(h.root_attr("anchor").as_deref(), Some("overview"));

    // Read actual laid-out content Y positions from HeadlessBackend to verify exact sync.
    let main_id = h.find("docs-main-scroll");
    let main_rect = h.backend.layout_of(main_id).expect("main scroll rect");
    let (_, content_h) = h
        .backend
        .scene()
        .scroll_content_size(h.surface.store(), main_id)
        .expect("content size");
    assert!(
        content_h > main_rect.height,
        "page should overflow short viewport (content_h={content_h}, vp={})",
        main_rect.height
    );

    let arch_rect = h
        .backend
        .layout_of(h.find("docs-heading-architecture"))
        .expect("arch heading rect");
    let api_rect = h
        .backend
        .layout_of(h.find("docs-heading-api-reference"))
        .expect("api heading rect");
    let arch_content_y = arch_rect.y - main_rect.y;
    let api_content_y = api_rect.y - main_rect.y;

    // 1. Scrolling down to Architecture updates active_anchor without bumping anchor_nav_seq
    //    or requested_scroll_seq (never fights user scroll).
    let seq_before = h
        .handle
        .read_with(|s| (s.anchor_nav_seq, s.scroll_spy.requested_scroll().1))
        .unwrap();
    h.scroll_main(arch_content_y - 10.0, content_h);
    assert_eq!(h.root_attr("anchor").as_deref(), Some("architecture"));
    let seq_after = h
        .handle
        .read_with(|s| (s.anchor_nav_seq, s.scroll_spy.requested_scroll().1))
        .unwrap();
    assert_eq!(
        seq_before, seq_after,
        "scroll-spy must not bump anchor_nav_seq or requested_scroll_seq"
    );

    // 2. Scrolling down to API Reference updates active_anchor to api-reference.
    h.scroll_main(api_content_y - 10.0, content_h);
    assert_eq!(h.root_attr("anchor").as_deref(), Some("api-reference"));

    // 3. Scrolling to bottom clamps to trailing short section (`trailing-faq`).
    let max_scroll = (content_h - main_rect.height).max(0.0);
    h.scroll_main(max_scroll, content_h);
    assert_eq!(h.root_attr("anchor").as_deref(), Some("trailing-faq"));

    // 4. Programmatic ToC click on `architecture` sets Scroll::requested_scroll_y/seq and
    //    suppresses immediate post-jump echo within ±2px.
    let toc_arch = h.find("docs-toc-architecture");
    h.press(toc_arch);
    assert_eq!(h.root_attr("anchor").as_deref(), Some("architecture"));
    let scroll_row = h.surface.store().try_row::<Scroll>(main_id).expect("Scroll row");
    let req_y = scroll_row
        .requested_scroll_y()
        .expect("ToC click must populate requested_scroll_y");
    assert!(
        scroll_row.requested_scroll_seq() > 0,
        "ToC click must bump requested_scroll_seq"
    );
    assert!(
        (req_y - (arch_content_y - 24.0).max(0.0).min(max_scroll)).abs() < 1.0,
        "unexpected requested_scroll_y={req_y} vs arch_content_y={arch_content_y}"
    );
    // Echo scroll at req_y is suppressed; manual scroll back to 0 activates `overview`.
    h.scroll_main(req_y, content_h);
    assert_eq!(h.root_attr("anchor").as_deref(), Some("architecture"));
    h.scroll_main(0.0, content_h);
    assert_eq!(h.root_attr("anchor").as_deref(), Some("overview"));
}

#[test]
fn back_forward_restores_each_entry_scroll_and_new_entries_start_at_top() {
    let mut h = DocsHarness::mount(2000, DocsViewport::new(1280.0, 360.0));
    let main_id = h.find("docs-main-scroll");
    let (_, content_h) = h
        .backend
        .scene()
        .scroll_content_size(h.surface.store(), main_id)
        .expect("content size");
    let requested = |h: &DocsHarness| {
        let row = h.surface.store().try_row::<Scroll>(h.find("docs-main-scroll")).expect("Scroll row");
        (row.requested_scroll_y(), row.requested_scroll_seq())
    };
    let entry = |h: &DocsHarness| h.handle.read_with(|s| s.history_entry()).expect("mounted");

    // Read the guide down to 140pt, then follow a link: a new entry at the top.
    h.scroll_main(140.0, content_h);
    let guide_entry = entry(&h);
    h.handle.write_with(|s| s.navigate(DocsRoute::new("/other"))).expect("mounted");
    h.commit_and_drain_layout();
    let other_entry = entry(&h);
    assert_ne!(guide_entry, other_entry, "a route change opens a new history entry");
    let (y, seq_after_push) = requested(&h);
    assert_eq!(y.unwrap_or(0.0), 0.0, "forward navigation lands at the top");

    // Back: the guide entry comes back at 140pt and scroll-spy follows the restored offset.
    h.scroll_main(30.0, content_h);
    h.handle
        .write_with(|s| s.restore_history_entry(DocsRoute::new("/"), Some(guide_entry), None))
        .expect("mounted");
    h.commit_and_drain_layout();
    assert_eq!(h.root_attr("route").as_deref(), Some("/"));
    let (y, seq) = requested(&h);
    assert_eq!(y, Some(140.0), "Back restores the offset the entry was left at");
    assert!(seq > seq_after_push, "restoring re-requests the scroll");
    assert_eq!(entry(&h), guide_entry);

    // Forward: the other entry restores the 30pt it was left at.
    h.scroll_main(200.0, content_h);
    h.handle
        .write_with(|s| s.restore_history_entry(DocsRoute::new("/other"), Some(other_entry), None))
        .expect("mounted");
    h.commit_and_drain_layout();
    assert_eq!(requested(&h).0, Some(30.0));

    // Back again remembers the 200pt read on the guide since.
    h.handle
        .write_with(|s| s.restore_history_entry(DocsRoute::new("/"), Some(guide_entry), None))
        .expect("mounted");
    h.commit_and_drain_layout();
    assert_eq!(requested(&h).0, Some(200.0));

    // An unstamped entry (native `#fragment` navigation) jumps to its anchor instead.
    h.handle
        .write_with(|s| {
            s.restore_history_entry(DocsRoute::new("/"), None, Some("architecture".to_owned()))
        })
        .expect("mounted");
    h.commit_and_drain_layout();
    assert_eq!(h.root_attr("anchor").as_deref(), Some("architecture"));
    assert!(requested(&h).0.is_some_and(|y| y > 0.0));

    // Re-navigating to the active route stays in its entry (no phantom history entry).
    let before = entry(&h);
    h.handle.write_with(|s| s.navigate(DocsRoute::new("/"))).expect("mounted");
    assert_eq!(entry(&h), before);
}

/// Hosts such as `WebBackend` swallow programmatic scroll echoes: Back to a scrolled-down entry
/// still highlights the heading at the restored offset, and an anchor jump that never echoed is
/// the offset its entry remembers.
#[test]
fn back_forward_highlights_the_restored_heading_and_remembers_unechoed_jumps() {
    let mut h = DocsHarness::mount(2000, DocsViewport::new(1280.0, 360.0));
    let main_id = h.find("docs-main-scroll");
    let (_, content_h) = h
        .backend
        .scene()
        .scroll_content_size(h.surface.store(), main_id)
        .expect("content size");
    let requested_y = |h: &DocsHarness| {
        h.surface
            .store()
            .try_row::<Scroll>(h.find("docs-main-scroll"))
            .expect("Scroll row")
            .requested_scroll_y()
    };
    let entry = |h: &DocsHarness| h.handle.read_with(|s| s.history_entry()).expect("mounted");
    let back = |h: &mut DocsHarness, route: &str, key: u64| {
        h.handle
            .write_with(|s| s.restore_history_entry(DocsRoute::new(route), Some(key), None))
            .expect("mounted");
        h.commit_and_drain_layout();
    };

    // Read down to the bottom (the container clamps at `content_h - vp_h`): only the bottom
    // clamp activates the short trailing section there.
    let vp_h = h.backend.layout_of(main_id).expect("main scroll rect").height;
    let max_scroll = (content_h - vp_h).max(0.0);
    assert!(max_scroll > 0.0, "the page overflows (content_h={content_h}, vp_h={vp_h})");
    h.scroll_main(max_scroll, content_h);
    let deep = h.root_attr("anchor").expect("active heading");
    assert_eq!(deep, "trailing-faq");
    let guide = entry(&h);
    h.handle.write_with(|s| s.navigate(DocsRoute::new("/other"))).expect("mounted");
    h.commit_and_drain_layout();
    let other = entry(&h);

    // Back without any scroll echo: layout metrics alone re-evaluate the restored offset, and
    // the entry's remembered content height keeps the bottom clamp.
    h.handle
        .write_with(|s| s.restore_history_entry(DocsRoute::new("/"), Some(guide), None))
        .expect("mounted");
    h.commit_and_drain_layout();
    let restored = h
        .handle
        .read_with(|s| (s.scroll_spy.scroll_y(), s.scroll_spy.content_height()))
        .expect("mounted");
    assert_eq!(
        restored,
        (max_scroll, content_h),
        "Back restores the offset and content height before any scroll event"
    );
    assert_eq!(requested_y(&h), Some(max_scroll));
    assert_eq!(h.root_attr("anchor").as_deref(), Some(deep.as_str()));

    // A ToC jump whose echo never arrives is still the offset this entry is left at.
    h.scroll_main(0.0, content_h);
    assert_eq!(h.root_attr("anchor").as_deref(), Some("overview"));
    h.press(h.find("docs-toc-architecture"));
    let jump_y = requested_y(&h).expect("jump target");
    assert!(jump_y > 0.0);
    h.handle.write_with(|s| s.navigate(DocsRoute::new("/other"))).expect("mounted");
    h.commit_and_drain_layout();
    back(&mut h, "/", guide);
    assert_eq!(requested_y(&h), Some(jump_y), "Back restores the unechoed jump target");
    assert_eq!(h.root_attr("anchor").as_deref(), Some("architecture"));
    let _ = other;
}
