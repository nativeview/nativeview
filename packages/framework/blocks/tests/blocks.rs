//! Integration and `CountingAlloc` zero-allocation tests covering all 19 compiled items in
//! `nativeview-blocks` (`blocks`, `hooks`, `themes`, `effects`).

use std::hint::black_box;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_blocks::blocks::{
    AiChatThread, AuthCard, ChatMessage, CommandDialog, CommandEntry, DashboardMetric,
    DashboardShell, DataTableRow, DataTableView, FileDropzone, SettingsPanel, SidebarShell,
};
use nativeview_blocks::effects::{
    AnimatedTabsPill, BentoGrid, BentoTile, Marquee, MarqueeController, NumberTicker,
    NumberTickerSpring, ShimmerButton, SpotlightCard,
};
use nativeview_blocks::hooks::{
    use_debounce, use_media_query, use_media_query_for_width, use_prefers_reduced_motion,
    use_size_class, DebouncedState, MediaBreakpoint,
};
use nativeview_blocks::themes::{
    emerald_preset_code, rose_preset_code, shadcn_zinc_preset_code, EmeraldThemeProvider,
    RoseThemeProvider, ShadcnZincThemeProvider,
};
use nativeview_motion::SpringSpec;
use nativeview_reactive::{LocalSignal, ReactiveRuntime};
use nativeview_test_support::measure_allocs;
use nativeview_ui::{Theme, ThemeProvider};
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text};

nativeview_test_support::install_counting_allocator!();

fn assert_mounts(f: impl Fn() -> AnyView + 'static) {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(f())
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("surface commit succeeds");
    assert!(surface.store().live_nodes().count() > 0);
}

#[test]
fn all_eight_starter_blocks_mount_cleanly_over_real_nativeview_ui() {
    assert_mounts(|| AnyView::new(AuthCard::builder().build()));
    assert_mounts(|| {
        AnyView::new(
            SidebarShell::builder()
                .sidebar(AnyView::new(Text("Nav")))
                .content(AnyView::new(Text("Main")))
                .build(),
        )
    });
    assert_mounts(|| AnyView::new(SettingsPanel::builder().build()));
    assert_mounts(|| {
        AnyView::new(
            DashboardShell::builder()
                .title("Overview".to_owned())
                .metrics(vec![DashboardMetric {
                    label: "Active".to_owned(),
                    value: "1,284".to_owned(),
                    delta: "+12%".to_owned(),
                }])
                .sidebar(AnyView::new(Text("Nav")))
                .body(AnyView::new(Text("Body")))
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            DataTableView::builder()
                .title("Services".to_owned())
                .rows(vec![DataTableRow {
                    id: "api".to_owned(),
                    name: "API".to_owned(),
                    status: "Healthy".to_owned(),
                    metric: "12 ms".to_owned(),
                }])
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            AiChatThread::builder()
                .messages(vec![ChatMessage {
                    role: "assistant".to_owned(),
                    text: "Hello!".to_owned(),
                }])
                .build(),
        )
    });
    assert_mounts(|| AnyView::new(FileDropzone::builder().build()));
    assert_mounts(|| {
        AnyView::new(
            CommandDialog::builder()
                .entries(vec![CommandEntry {
                    id: "open".to_owned(),
                    label: "Open file".to_owned(),
                    shortcut: "⌘O".to_owned(),
                }])
                .build(),
        )
    });
}

#[test]
fn all_themes_and_effects_mount_cleanly_over_real_nativeview_ui() {
    assert_eq!(shadcn_zinc_preset_code().radius_px, 6);
    assert_eq!(rose_preset_code().radius_px, 8);
    assert_eq!(emerald_preset_code().radius_px, 8);

    assert_mounts(|| {
        AnyView::new(
            ShadcnZincThemeProvider::builder()
                .children(AnyView::new(Text("Zinc")))
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            RoseThemeProvider::builder()
                .children(AnyView::new(Text("Rose")))
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            EmeraldThemeProvider::builder()
                .children(AnyView::new(Text("Emerald")))
                .build(),
        )
    });

    assert_mounts(|| AnyView::new(NumberTicker::builder().target(42.0).build()));
    assert_mounts(|| {
        AnyView::new(
            AnimatedTabsPill::builder()
                .default_value("one".to_owned())
                .triggers(vec![
                    ("one".to_owned(), "One".to_owned()),
                    ("two".to_owned(), "Two".to_owned()),
                ])
                .panels(vec![
                    ("one".to_owned(), ChildrenFn::new(|| AnyView::new(Text("Panel 1")))),
                    ("two".to_owned(), ChildrenFn::new(|| AnyView::new(Text("Panel 2")))),
                ])
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            Marquee::builder()
                .items(vec![AnyView::new(Text("Item A")), AnyView::new(Text("Item B"))])
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            BentoGrid::builder()
                .tiles(vec![AnyView::new(
                    BentoTile::builder()
                        .title("Latency".to_owned())
                        .description("P99 under 2 ms".to_owned())
                        .col_span(2)
                        .build(),
                )])
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            ShimmerButton::builder()
                .children(AnyView::new(Text("Deploy")))
                .build(),
        )
    });
    assert_mounts(|| {
        AnyView::new(
            SpotlightCard::builder()
                .children(AnyView::new(Node::new().child(Text("Spotlight"))))
                .build(),
        )
    });
}

#[test]
fn hooks_and_controllers_satisfy_copy_and_zero_allocation_contracts() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<DebouncedState<u32>>();
    assert_copy::<MarqueeController>();

    let (_, probe) = measure_allocs(|| black_box(Box::new(1u8)));
    assert!(probe.allocs >= 1, "CountingAlloc positive control");

    // Pure spring step + breakpoint matching allocate 0 bytes.
    let mut spring = NumberTickerSpring::new(0.0, SpringSpec::snappy());
    spring.retarget(250.0);
    let (_, spring_stats) = measure_allocs(|| {
        for _ in 0..120 {
            black_box(spring.step(1.0 / 120.0, false));
        }
        black_box(MediaBreakpoint::Xl.matches(1280.0))
    });
    assert_eq!(spring_stats.allocs, 0, "spring stepping must allocate 0 bytes");

    let rt = ReactiveRuntime::new();
    let _guard = rt.enter();
    let debounced = use_debounce(0u32, 200);
    let width = LocalSignal::new(1024.0f32);
    let marquee = MarqueeController::new(60.0, 500.0);
    let _ = use_size_class();
    let _ = use_prefers_reduced_motion();
    let _ = use_media_query(MediaBreakpoint::Md);

    let (_, hook_stats) = measure_allocs(|| {
        debounced.push(1, 100);
        assert!(!debounced.flush_if_ready(250));
        assert!(debounced.flush_if_ready(300));
        assert_eq!(debounced.value(), 1);
        assert!(use_media_query_for_width(width, MediaBreakpoint::Xl));
        marquee.advance(0.1, false);
        assert!(marquee.offset_px() > 0.0);
    });
    assert_eq!(hook_stats.allocs, 0, "steady-state hook/controller ticks must allocate 0 bytes");
    drop(_guard);
}
