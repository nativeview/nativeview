//! Zero-allocation steady-state guards and compound primitive integration tests.

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{HostToolkit, PlatformOs, SizeClass, TraitEnvironment};
use nativeview_primitives::{
    dialog, popover, select, switch, tabs, FocusableEntry, Orientation, PresentationCaps,
    PresentationMode, PresentationPolicy, RovingFocus, TypeaheadBuffer,
};
use nativeview_test_support::{measure_allocs, CountingAlloc};
use nativeview_view::{AnyView, ReactiveSurface, Text};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn presentation_policy_resolve_is_zero_alloc() {
    let env = TraitEnvironment::default()
        .with::<PlatformOs>(PlatformOs::Ios)
        .with::<HostToolkit>(HostToolkit::UiKit)
        .with::<SizeClass>(SizeClass::Compact);
    let policy = PresentationPolicy::ADAPTIVE;

    let ((), stats) = measure_allocs(|| {
        for _ in 0..1_000 {
            let mode = policy
                .resolve_in(&env)
                .with_capabilities(PresentationCaps::ALL);
            assert_eq!(mode, PresentationMode::Native);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "PresentationPolicy::resolve_in must be 0-alloc"
    );
}

#[test]
fn roving_focus_tab_index_and_typeahead_hot_paths_are_zero_alloc() {
    let roving = RovingFocus::with_items(
        Orientation::Horizontal,
        ["a", "b", "c", "d"].into_iter().map(FocusableEntry::new),
    );
    let mut ta = TypeaheadBuffer::new();
    let labels = ["Alpha", "Beta", "Gamma", "Delta"];
    // Prime buffer capacity once; steady-state lookups are strictly 0-alloc.
    assert!(ta.push_key("g", 0));

    let ((), stats) = measure_allocs(|| {
        for i in 0..500u64 {
            assert_eq!(roving.tab_index_for(0), 0);
            assert_eq!(roving.tab_index_for(1), -1);
            assert!(ta.push_key("b", 1_000 + i * 1_000));
            assert_eq!(
                ta.match_option(&labels, Some(0), |s| s, |_| false),
                Some(1)
            );
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "RovingFocus::tab_index_for and TypeaheadBuffer steady-state queries must be 0-alloc"
    );
}

#[test]
fn compound_primitives_mount_cleanly_in_headless() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        dialog::Root::builder()
            .default_open(true)
            .children(AnyView::new(
                popover::Root::builder()
                    .default_open(true)
                    .children(AnyView::new(
                        tabs::Root::builder()
                            .default_value("one".to_owned())
                            .children(AnyView::new(
                                switch::Root::builder()
                                    .default_checked(true)
                                    .children(AnyView::new(
                                        select::Root::builder()
                                            .default_value(Some("a".to_owned()))
                                            .children(AnyView::new(Text("primitives-ok")))
                                            .build(),
                                    ))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            ))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    assert!(surface.store().live_nodes().count() > 0);
}
