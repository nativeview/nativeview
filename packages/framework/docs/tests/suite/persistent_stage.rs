//! Deterministic tests for persistent cross-route stage mounting, reactive `StageContext`
//! route/chapter updates, typed `StageCommand` delivery, and clean unmount/swap on leaving or
//! switching stage keys.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_docs::primitives::stage::{StageActionSpec, StageActionStrip, page_stage};
use nativeview_docs::state::{StageContext, try_use_stage_context};
use nativeview_docs::{
    DocsHostServices, DocsRoute, DocsSiteConfig, DocsStateHandle, DocsViewport, PlaygroundMeta,
    PlaygroundRegistry, create_docs_surface_with_viewport,
};
use nativeview_mdx::{CompileOptions, SiteSource, compile_site};
use nativeview_reactive::{LocalSignal, create_effect, on_cleanup};
use nativeview_test_support::text::{subtree_text, TextScope};
use nativeview_view::{Node, ReactiveSurface, Text};

use crate::common::find_visible_test_id_where;

struct StageHarness {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    handle: DocsStateHandle,
    frame: u64,
}

impl StageHarness {
    fn navigate(&mut self, route: &str) {
        let target = DocsRoute::new(route);
        self.handle
            .write_with(|s| s.navigate(target))
            .expect("bound state handle");
        self.commit();
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.surface
            .commit_to(FrameId(self.frame), &mut self.backend)
            .expect("commit_to");
    }

    fn find(&self, test_id: &str) -> Option<NodeId> {
        find_visible_test_id_where(self.surface.store(), |tid| tid == test_id)
    }

    fn text_of(&self, test_id: &str) -> String {
        let node = self
            .find(test_id)
            .unwrap_or_else(|| panic!("missing test_id={test_id}"));
        subtree_text(self.surface.store(), node, TextScope::All)
    }

    fn press(&mut self, test_id: &str) {
        let node = self
            .find(test_id)
            .unwrap_or_else(|| panic!("missing test_id={test_id}"));
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, node, TimestampUs(self.frame * 1000), 4.0, 4.0);
        assert!(self.surface.dispatch_events(batch.as_validated()));
        self.commit();
    }
}

fn build_stage_site() -> Arc<nativeview_mdx::CompiledSite> {
    let mut src = SiteSource::new();
    src.insert(
        "modules/index.mdx",
        "---\ntitle: Modules Overview\n---\n\n# Modules Overview\n\nNo stage here.",
    );
    src.insert(
        "modules/camera/index.mdx",
        "---\ntitle: Camera Overview\nstage: module-camera\n---\n\n# Camera Overview\n\nCamera intro.",
    );
    src.insert(
        "modules/camera/capture-photo-and-video.mdx",
        "---\ntitle: Capture Photo and Video\nstage: module-camera\n---\n\n# Capture Photo and Video\n\nPhoto & video.",
    );
    src.insert(
        "modules/camera/zoom-focus-and-exposure.mdx",
        "---\ntitle: Zoom, Focus and Exposure\nstage: module-camera\n---\n\n# Zoom, Focus and Exposure\n\nOptics.",
    );
    src.insert(
        "modules/motion/index.mdx",
        "---\ntitle: Motion Overview\nstage: module-motion\n---\n\n# Motion Overview\n\nMotion intro.",
    );
    src.insert(
        "modules/motion/layout-and-presence.mdx",
        "---\ntitle: Presence and Layout\n---\n\n# Presence and Layout\n\nInherits motion stage.",
    );
    Arc::new(compile_site(&src, &CompileOptions::default()))
}

#[test]
fn persistent_stage_mounts_once_across_sibling_routes_adapts_reactively_and_unmounts_cleanly() {
    let cam_mounts = Arc::new(AtomicUsize::new(0));
    let cam_unmounts = Arc::new(AtomicUsize::new(0));
    let cam_cmd_fires = Arc::new(AtomicUsize::new(0));
    let motion_mounts = Arc::new(AtomicUsize::new(0));
    let motion_unmounts = Arc::new(AtomicUsize::new(0));

    let mut playgrounds = PlaygroundRegistry::new();
    {
        let mounts = Arc::clone(&cam_mounts);
        let unmounts = Arc::clone(&cam_unmounts);
        let cmd_fires = Arc::clone(&cam_cmd_fires);
        playgrounds.register(
            PlaygroundMeta::new("module-camera", "Camera Stage", ""),
            move || {
                mounts.fetch_add(1, Ordering::SeqCst);
                let unmounts = Arc::clone(&unmounts);
                let cmd_fires = Arc::clone(&cmd_fires);
                on_cleanup(move || {
                    unmounts.fetch_add(1, Ordering::SeqCst);
                });

                let ctx: Option<StageContext> = try_use_stage_context();
                let zoom = LocalSignal::new("1x".to_owned());
                let last_seq = Cell::new(ctx.map_or(0, |c| c.latest_command_seq()));
                create_effect(move || {
                    let Some(c) = ctx else { return };
                    let Some(cmd) = c.last_command() else { return };
                    if cmd.seq == last_seq.get() || !cmd.matches_stage("camera") {
                        return;
                    }
                    last_seq.set(cmd.seq);
                    cmd_fires.fetch_add(1, Ordering::SeqCst);
                    if cmd.action == "camera.zoom" {
                        let next = cmd.value.unwrap_or_else(|| "2x".to_owned());
                        zoom.set(next.clone());
                        c.set_feedback(format!("Applied {next} zoom"));
                    }
                });

                let route_label = move || {
                    ctx.map_or_else(String::new, |c| c.active_route().as_str().to_owned())
                };
                let chapter_label = move || {
                    ctx.and_then(|c| c.chapter_slug())
                        .unwrap_or_else(|| "overview".to_owned())
                };
                Node::new()
                    .test_id("probe-camera-stage")
                    .child(Text(route_label).test_id("probe-camera-route"))
                    .child(Text(chapter_label).test_id("probe-camera-chapter"))
                    .child(Text(move || zoom.get()).test_id("probe-camera-zoom"))
                    .child(StageActionStrip::new(
                        Some("Apply".to_owned()),
                        vec![
                            StageActionSpec::new("zoom-2x", "2x Zoom", "camera.zoom", Some("2x"))
                                .for_stage("camera"),
                        ],
                    ))
            },
        );
    }
    {
        let mounts = Arc::clone(&motion_mounts);
        let unmounts = Arc::clone(&motion_unmounts);
        playgrounds.register(
            PlaygroundMeta::new("module-motion", "Motion Stage", ""),
            move || {
                mounts.fetch_add(1, Ordering::SeqCst);
                let unmounts = Arc::clone(&unmounts);
                on_cleanup(move || {
                    unmounts.fetch_add(1, Ordering::SeqCst);
                });
                let ctx = try_use_stage_context();
                Node::new()
                    .test_id("probe-motion-stage")
                    .child(
                        Text(move || {
                            ctx.and_then(|c| c.chapter_slug())
                                .unwrap_or_else(|| "overview".to_owned())
                        })
                        .test_id("probe-motion-chapter"),
                    )
            },
        );
    }

    let handle = DocsStateHandle::new();
    let config = DocsSiteConfig::new("Persistent Stage Test")
        .with_docs_prefix("/docs")
        .with_state_handle(handle.clone());
    let mut surface = create_docs_surface_with_viewport(
        SurfaceId::ROOT,
        "/docs/modules/camera",
        DocsViewport::desktop_default(),
        config,
        build_stage_site(),
        Arc::new(playgrounds),
        DocsHostServices::new(),
    );
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let mut h = StageHarness {
        surface,
        backend,
        handle,
        frame: 1,
    };

    // 1. Initial mount on /docs/modules/camera: camera stage mounts exactly once.
    assert_eq!(cam_mounts.load(Ordering::SeqCst), 1);
    assert_eq!(cam_unmounts.load(Ordering::SeqCst), 0);
    assert_eq!(h.text_of("docs-page-title"), "Camera Overview");
    assert_eq!(h.text_of("probe-camera-route"), "/docs/modules/camera");
    assert_eq!(h.text_of("probe-camera-chapter"), "overview");

    // Reading column (`docs-split-stage-main`) precedes stage aside (`docs-split-stage-aside`) so
    // narrow mobile viewports show breadcrumbs + <h1> first above the stage.
    let split = h.find("docs-split-stage").expect("split stage");
    let main_id = h.find("docs-split-stage-main").expect("split stage main");
    let aside_id = h.find("docs-split-stage-aside").expect("split stage aside");
    assert_eq!(h.surface.store().children(split), &[main_id, aside_id]);

    // On narrow screens a link below the title scrolls to the stage, on every page of the module.
    let jump_to_stage = |h: &mut StageHarness, stage_y: f32| {
        h.handle
            .write_with(|s| {
                s.record_main_scroll_layout(56.0, 700.0);
                s.record_heading_layout("live-demo", stage_y);
            })
            .expect("bound state handle");
        h.press("docs-stage-jump");
        h.handle.read_with(|s| s.scroll_spy.requested_scroll().0).expect("bound state handle")
    };
    assert_eq!(jump_to_stage(&mut h, 2056.0), Some(1976.0));

    // Dispatch a StageCommand via the composable StageActionStrip and verify live state + feedback.
    h.press("docs-stage-action-zoom-2x");
    assert_eq!(cam_cmd_fires.load(Ordering::SeqCst), 1);
    assert_eq!(h.text_of("probe-camera-zoom"), "2x");
    assert_eq!(h.text_of("docs-stage-feedback"), "Applied 2x zoom");

    // 2. Navigate to sibling route 2: left reading pane swaps, stage stays mounted (mount count == 1!)
    //    and preserves its live zoom state ("2x") while active_route updates reactively.
    h.navigate("/docs/modules/camera/capture-photo-and-video");
    assert_eq!(cam_mounts.load(Ordering::SeqCst), 1, "camera stage must NOT remount across sibling route 2");
    assert_eq!(cam_unmounts.load(Ordering::SeqCst), 0);
    assert_eq!(h.text_of("docs-page-title"), "Capture Photo and Video");
    assert_eq!(
        h.text_of("probe-camera-route"),
        "/docs/modules/camera/capture-photo-and-video"
    );
    assert_eq!(h.text_of("probe-camera-chapter"), "capture-photo-and-video");
    h.press("docs-stage-jump");
    assert_eq!(
        h.handle.read_with(|s| s.scroll_spy.requested_scroll().0).expect("bound state handle"),
        Some(1976.0),
        "a stage that stayed in place is still found",
    );
    assert_eq!(h.text_of("probe-camera-zoom"), "2x", "live stage state survives sibling navigation");

    // 3. Navigate to sibling route 3: still mount count == 1, route/chapter update live.
    h.navigate("/docs/modules/camera/zoom-focus-and-exposure");
    assert_eq!(cam_mounts.load(Ordering::SeqCst), 1, "camera stage must NOT remount across sibling route 3");
    assert_eq!(cam_unmounts.load(Ordering::SeqCst), 0);
    assert_eq!(h.text_of("docs-page-title"), "Zoom, Focus and Exposure");
    assert_eq!(
        h.text_of("probe-camera-route"),
        "/docs/modules/camera/zoom-focus-and-exposure"
    );
    assert_eq!(h.text_of("probe-camera-chapter"), "zoom-focus-and-exposure");
    assert_eq!(h.text_of("probe-camera-zoom"), "2x");

    // 4. Navigate to /docs/modules (stage_key == None): camera stage cleanly unmounts!
    h.navigate("/docs/modules");
    assert_eq!(cam_unmounts.load(Ordering::SeqCst), 1, "leaving stage routes must unmount camera stage");
    assert!(h.find("probe-camera-stage").is_none());
    assert!(h.find("docs-split-stage").is_none(), "prose page must not mount split stage");
    assert_eq!(h.text_of("docs-page-title"), "Modules Overview");

    // 5. Navigate to /docs/modules/motion (stage_key == "motion"): motion mounts once, receives no
    //    leaked camera feedback, and persists into /docs/modules/motion/layout-and-presence.
    h.navigate("/docs/modules/motion");
    assert_eq!(motion_mounts.load(Ordering::SeqCst), 1);
    assert_eq!(motion_unmounts.load(Ordering::SeqCst), 0);
    assert_eq!(h.text_of("probe-motion-chapter"), "overview");
    assert!(
        h.find("docs-stage-feedback").is_none(),
        "swapping to motion must clear camera feedback"
    );

    h.navigate("/docs/modules/motion/layout-and-presence");
    assert_eq!(motion_mounts.load(Ordering::SeqCst), 1, "motion stage persists across inherited sibling route");
    assert_eq!(motion_unmounts.load(Ordering::SeqCst), 0);
    assert_eq!(h.text_of("docs-page-title"), "Presence and Layout");
    assert_eq!(h.text_of("probe-motion-chapter"), "layout-and-presence");

    // 6. Switching from motion back to camera unmounts motion and mounts camera cleanly without
    //    re-firing the stale zoom command or leaking stale feedback.
    h.navigate("/docs/modules/camera");
    assert_eq!(motion_unmounts.load(Ordering::SeqCst), 1);
    assert_eq!(cam_mounts.load(Ordering::SeqCst), 2);
    assert!(h.find("probe-camera-stage").is_some());
    assert_eq!(
        cam_cmd_fires.load(Ordering::SeqCst),
        1,
        "stale StageCommand must never re-fire on remount"
    );
    assert_eq!(h.text_of("probe-camera-zoom"), "1x");
    assert!(
        h.find("docs-stage-feedback").is_none(),
        "stale feedback must not survive remount"
    );
}

#[test]
fn page_stage_filters_out_none_and_off_opt_outs() {
    let mut src = SiteSource::new();
    src.insert("a.mdx", "---\ntitle: A\nstage: module-camera\n---\n\nA");
    src.insert("b.mdx", "---\ntitle: B\nstage: none\n---\n\nB");
    src.insert("c.mdx", "---\ntitle: C\nstage: OFF\n---\n\nC");
    let site = compile_site(&src, &CompileOptions::default());
    assert_eq!(page_stage(site.page("/a").expect("a")), Some("module-camera"));
    assert_eq!(page_stage(site.page("/b").expect("b")), None);
    assert_eq!(page_stage(site.page("/c").expect("c")), None);
}
