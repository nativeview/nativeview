//! Zero-allocation steady-state guards and compound primitive integration tests.

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{HostToolkit, PlatformOs, SizeClass, TraitEnvironment};
use nativeview_primitives::{
    combobox, dialog, dropzone, field, number_field, pin_input, popover, select, switch, tabs,
    tag_input, toast, CorridorConfig, CorridorDecision, FocusableEntry, HoverCorridor, Orientation,
    PointerSample, PresentationCaps, PresentationMode, PresentationPolicy, Rect, RovingFocus,
    TypeaheadBuffer,
};
use nativeview_test_support::measure_allocs;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

nativeview_test_support::install_counting_allocator!();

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
fn hover_corridor_pointer_move_hot_path_is_zero_alloc() {
    let trigger = Rect::new(40.0, 100.0, 150.0, 32.0);
    let submenu = Rect::new(200.0, 100.0, 180.0, 200.0);
    let desc = [Rect::new(380.0, 140.0, 160.0, 160.0)];
    let mut corridor = HoverCorridor::new(CorridorConfig::default());

    let ((), stats) = measure_allocs(|| {
        for i in 0..1_000u64 {
            assert!(corridor.arm(
                PointerSample::mouse(140.0, 116.0, i * 100_000),
                Some(trigger),
                Some(submenu),
            ));
            let d1 = corridor.on_pointer_move(
                PointerSample::mouse(170.0, 155.0, i * 100_000 + 16_000),
                Some(trigger),
                Some(submenu),
                &desc,
            );
            assert!(matches!(d1, CorridorDecision::Hold { .. }));
            let d2 = corridor.on_pointer_move(
                PointerSample::mouse(215.0, 200.0, i * 100_000 + 32_000),
                Some(trigger),
                Some(submenu),
                &desc,
            );
            assert_eq!(d2, CorridorDecision::InsideTarget);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "HoverCorridor arm + on_pointer_move hot path must be strictly 0-alloc"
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
                                            .children(AnyView::new((
                                                dropzone::Root::builder()
                                                    .children(AnyView::new(Text("dz")))
                                                    .build(),
                                                combobox::Root::builder()
                                                    .children(AnyView::new(
                                                        combobox::Input::builder().build(),
                                                    ))
                                                    .build(),
                                                toast::Provider::builder()
                                                    .children(AnyView::new(
                                                        toast::Viewport::builder()
                                                            .children(AnyView::new(Text("t")))
                                                            .build(),
                                                    ))
                                                    .build(),
                                                number_field::Root::builder()
                                                    .children(AnyView::new(
                                                        number_field::Input::builder().build(),
                                                    ))
                                                    .build(),
                                                pin_input::Root::builder()
                                                    .length(4)
                                                    .children(AnyView::new(
                                                        pin_input::Slot::builder().index(0).build(),
                                                    ))
                                                    .build(),
                                                tag_input::Root::builder()
                                                    .children(AnyView::new(
                                                        tag_input::Input::builder().build(),
                                                    ))
                                                    .build(),
                                                field::Root::builder()
                                                    .children(AnyView::new((
                                                        field::Control::builder()
                                                            .children(AnyView::new(Text("c")))
                                                            .build(),
                                                        field::Error::builder()
                                                            .children(ChildrenFn::new(|| {
                                                                Text("err")
                                                            }))
                                                            .build(),
                                                    )))
                                                    .build(),
                                            )))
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

#[test]
fn sheet_drag_and_presenter_hot_path_is_zero_alloc() {
    use nativeview_primitives::{
        PresenterEffectConfig, SheetDetent, SheetEdge, SheetPresenterState, SheetState,
    };
    use nativeview_tables::tables::Side;
    use nativeview_tables::LayoutDirection;

    let mut st = SheetState::new(
        SheetEdge::Bottom,
        &[SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
        1,
        900.0,
    )
    .with_open_immediate(true);
    let mut presenter = SheetPresenterState::new(PresenterEffectConfig::blurred(8.0));
    let tok = presenter.register(Side::Bottom, 1.0, None);

    st.begin_drag(true);
    let ((), stats) = measure_allocs(|| {
        for i in 0..200 {
            let dy = (i as f32) * 1.5;
            let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, dy, 0.0);
            presenter.update(tok, Side::Bottom, st.progress(), None);
            let _ = presenter.evaluate(false);
        }
        let _ = st.end_drag_2d(LayoutDirection::Ltr, 0.0, 200.0, true);
        for _ in 0..120 {
            let _ = st.step(1.0 / 60.0);
            presenter.update(tok, Side::Bottom, st.progress(), None);
            let _ = presenter.evaluate(false);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "SheetState drag + spring + SheetPresenterState hot path must be 0-alloc"
    );
}

#[test]
fn island_toast_spring_morph_retarget_and_swipe_hot_path_is_zero_alloc() {
    use nativeview_abi::DisplayCutout;
    use nativeview_interop::SafeAreaInsets;
    use nativeview_primitives::toast::{resolve_island_geometry, IslandToastPhysics};

    let di = DisplayCutout::dynamic_island(393.0);
    let notch = DisplayCutout::macbook_notch(1280.0);
    let ph = DisplayCutout::android_punch_hole(412.0);
    let sa = SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0);
    let mut phys = IslandToastPhysics::new();

    let ((), stats) = measure_allocs(|| {
        for cycle in 0..20u64 {
            let cutout = match cycle % 3 {
                0 => di,
                1 => notch,
                _ => ph,
            };
            let g1 = resolve_island_geometry(cutout, sa, 393.0, 336.0, 56.0);
            let g2 = resolve_island_geometry(cutout, sa, 393.0, 356.0, 84.0);
            phys.present(cycle * 2 + 1, g1, true);
            for _ in 0..8 {
                let _ = phys.step(1.0 / 60.0);
                let _ = phys.frame();
            }
            // Mid-flight retarget
            phys.present(cycle * 2 + 2, g2, true);
            for _ in 0..40 {
                let _ = phys.step(1.0 / 60.0);
                let _ = phys.frame();
            }
            // Swipe up + dismiss
            phys.begin_drag(80.0, 0);
            phys.update_drag(-14.0, 66.0, 16);
            phys.update_drag(-32.0, 48.0, 32);
            let _ = phys.end_drag();
            for _ in 0..60 {
                let _ = phys.step(1.0 / 60.0);
                let _ = phys.frame();
            }
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "IslandToastPhysics spring morphing, mid-flight retargeting, and swipe-up dismiss must be strictly 0-alloc"
    );
}

#[test]
fn pin_input_state_hot_paths_are_zero_alloc() {
    use nativeview_primitives::pin_input::PinInputState;

    let mut st = PinInputState::new(6, true);
    let ((), stats) = measure_allocs(|| {
        for _ in 0..500 {
            assert!(st.insert_text("3"));
            assert!(st.insert_text("31-342"));
            assert!(st.is_complete());
            assert!(st.is_group_filled(0, 3));
            assert!(st.is_group_filled(3, 6));
            assert!(st.value_matches_filtered("331-342"));
            st.focus(1);
            assert!(st.is_group_active(0, 3));
            assert!(st.apply_text_input("331342", "3313429"));
            assert!(st.set_slot(2, '0'));
            assert!(st.delete());
            assert!(st.backspace());
            st.move_visual(1, false);
            st.move_visual(-1, true);
            assert!(st.set_value("123-456"));
            assert!(st.apply_text_input("123456", ""));
            assert!(st.is_empty());
            assert!(!st.clear());
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "PinInputState edits, paste reconciliation, clear, delete, backspace, and navigation must be strictly 0-alloc"
    );
}
