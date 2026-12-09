//! Integration, zero-remount, zero-alloc, and Web SSR tests for frameless desktop titlebar
//! chrome: `classify_window_chrome_hit` (Windows 11 Snap Layouts `HTMAXBUTTON`, resize borders,
//! interactive exclusions), `TitlebarInsets` (`TraitKey`), `TitlebarInsetsProvider`, and
//! `WindowTitlebar`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FlexDirection, FrameId, InteractionEvent, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_web::WebBackend;
use nativeview_interop::traits::{
    classify_window_chrome_hit, ChromeRect, Locale, PlatformOs, ReactiveTraitStore,
    TitlebarHitTestInput, TitlebarInsets, TraitStore, WindowChromeHit,
    MACOS_TRAFFIC_LIGHTS_WIDTH_DP, WINDOWS_CAPTION_CONTROLS_WIDTH_DP,
};
use nativeview_reactive::{on_cleanup, LocalSignal};
use nativeview_store::Length;
use nativeview_tables::tables::{Accessibility, AlignSelf, Interaction, Layout};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::{Theme, ThemeProvider, TitlebarInsetsProvider, WindowTitlebar};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text, TraitProvider};

fn push_mouse_down(
    ev: &mut EventBatchBuf,
    surface_id: SurfaceId,
    node: nativeview_store::NodeId,
    ts_us: u64,
    pos: (f32, f32),
    pointer_id: u32,
    button: u8,
) {
    let flags = EventFlags::EMPTY.with_pointer_button(button);
    ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id, buttons: 1 << button, pointer_type: NV_POINTER_TYPE_MOUSE, flags, ..nativeview_abi::PointerEventInput::at(surface_id, node, TimestampUs(ts_us), InteractionEvent::PointerDown, pos.0, pos.1) });
}

#[test]
fn window_titlebar_adapts_safe_insets_toggles_controls_updates_aria_and_zero_remounts() {
    let cleanup_count = Rc::new(Cell::new(0u32));
    let drag_count = Rc::new(Cell::new(0u32));
    let max_count = Rc::new(Cell::new(0u32));
    let min_count = Rc::new(Cell::new(0u32));
    let close_count = Rc::new(Cell::new(0u32));
    let insets_slot: Rc<Cell<Option<LocalSignal<TitlebarInsets>>>> = Rc::new(Cell::new(None));
    let show_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let max_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));

    let clean_c = Rc::clone(&cleanup_count);
    let drag_c = Rc::clone(&drag_count);
    let max_c = Rc::clone(&max_count);
    let min_c = Rc::clone(&min_count);
    let close_c = Rc::clone(&close_count);
    let insets_cap = Rc::clone(&insets_slot);
    let show_cap = Rc::clone(&show_slot);
    let max_cap = Rc::clone(&max_slot);
    let root_store = ReactiveTraitStore::new_root(TraitStore::default());

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let ins_sig = LocalSignal::new(TitlebarInsets::platform_preset(PlatformOs::MacOs, false));
        let show_sig = LocalSignal::new(false);
        let max_sig = LocalSignal::new(false);
        insets_cap.set(Some(ins_sig));
        show_cap.set(Some(show_sig));
        max_cap.set(Some(max_sig));
        let cc = Rc::clone(&clean_c);
        on_cleanup(move || cc.set(cc.get() + 1));

        let dc = Rc::clone(&drag_c);
        let mc = Rc::clone(&max_c);
        let minc = Rc::clone(&min_c);
        let clc = Rc::clone(&close_c);

        TraitProvider::new(
            root_store.clone(),
            ThemeProvider::builder()
                .children(
                    TitlebarInsetsProvider::builder()
                        .insets(ins_sig)
                        .children(
                            WindowTitlebar::builder()
                                .title("Studio Workspace".to_owned())
                                .is_maximized(max_sig)
                                .show_window_controls(show_sig)
                                .test_id("tb")
                                .on_drag_start(move |_| dc.set(dc.get() + 1))
                                .on_toggle_maximize(move |_| mc.set(mc.get() + 1))
                                .on_minimize(move |_| minc.set(minc.get() + 1))
                                .on_close(move |_| clc.set(clc.get() + 1))
                                .leading(Node::new().test_id("tb-lead").child(Text("Tabs")).into_any_view())
                                .build()
                                .into_any_view(),
                        )
                        .build()
                        .into_any_view(),
                )
                .build(),
        )
    });
    let _ = surface.reconcile(FrameId(1));

    let theme = Theme::default();
    let tb_node = surface.store().find_by_test_id("tb").expect("tb node");
    let lead_id = surface.store().find_by_test_id("tb-lead").expect("tb-lead");
    let drag_node = surface.store().find_by_test_id("tb-drag").expect("tb-drag");

    // 1. drag_band stretches full titlebar height via AlignSelf::Stretch.
    assert_eq!(
        surface.store().try_row::<Layout>(drag_node).unwrap().align_self(),
        AlignSelf::Stretch
    );

    // 2. With show_window_controls = false, macOS reserves traffic-light physical left inset.
    assert_eq!(
        surface.store().try_row::<Layout>(tb_node).unwrap().padding_left(),
        Length::points(MACOS_TRAFFIC_LIGHTS_WIDTH_DP),
    );

    // 3. Switching show_window_controls -> true on macOS LTR places controls on physical LEFT
    //    (FlexDirection::RowReverse) and suppresses the 78 dp OS inset (no duplicate reservation).
    let show_sig = show_slot.get().expect("show signal");
    surface.runtime().run(|| show_sig.set(true));
    let _ = surface.reconcile(FrameId(2));
    {
        let lay = surface.store().try_row::<Layout>(tb_node).unwrap();
        assert_eq!(lay.padding_left(), Length::points(theme.spacing.xs));
        assert_eq!(lay.padding_right(), Length::points(theme.spacing.sm));
        assert_eq!(lay.flex_direction(), FlexDirection::RowReverse);
    }

    // 4. Switch live insets to Windows 11 RTL with show_window_controls = true -> NEVER double-reserves
    //    276 dp; keeps controls on physical LEFT and suppresses left OS inset (zero remounts!).
    let ins_sig = insets_slot.get().expect("insets signal");
    surface.runtime().run(|| {
        ins_sig.set(TitlebarInsets::platform_preset(PlatformOs::Windows, true));
    });
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(surface.store().find_by_test_id("tb-lead"), Some(lead_id));
    assert_eq!(cleanup_count.get(), 0);
    {
        let lay = surface.store().try_row::<Layout>(tb_node).unwrap();
        assert_eq!(lay.padding_left(), Length::points(theme.spacing.xs));
        assert_eq!(lay.padding_right(), Length::points(theme.spacing.sm));
        assert_eq!(lay.flex_direction(), FlexDirection::RowReverse);
    }

    // Toggle show_window_controls -> false on Windows RTL -> reserves 138 dp on physical LEFT.
    surface.runtime().run(|| show_sig.set(false));
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(
        surface.store().try_row::<Layout>(tb_node).unwrap().padding_left(),
        Length::points(WINDOWS_CAPTION_CONTROLS_WIDTH_DP),
    );

    // Switch to TitlebarInsets::NONE -> respects height == 0.0 (does NOT force 36.0 dp!).
    surface.runtime().run(|| ins_sig.set(TitlebarInsets::NONE));
    let _ = surface.reconcile(FrameId(5));
    assert_eq!(
        surface.store().try_row::<Layout>(tb_node).unwrap().min_height(),
        Length::points(0.0),
    );

    // Restore controls + Windows LTR and verify dynamic Maximize/Restore glyph + aria-label.
    let max_sig = max_slot.get().expect("max signal");
    surface.runtime().run(|| {
        ins_sig.set(TitlebarInsets::platform_preset(PlatformOs::Windows, false));
        show_sig.set(true);
    });
    let _ = surface.reconcile(FrameId(6));
    let max_btn = surface.store().find_by_test_id("tb-max").expect("tb-max");
    assert_eq!(
        surface.store().try_row::<Accessibility>(max_btn).unwrap().label(),
        "Maximize window"
    );
    let html_unmax = WebBackend::new().render_html(surface.store());
    assert!(html_unmax.contains("□"));
    assert!(html_unmax.contains("Maximize window"));

    surface.runtime().run(|| max_sig.set(true));
    let _ = surface.reconcile(FrameId(7));
    assert_eq!(
        surface.store().try_row::<Accessibility>(max_btn).unwrap().label(),
        "Restore window"
    );
    let html_max = WebBackend::new().render_html(surface.store());
    assert!(html_max.contains("❐"));
    assert!(html_max.contains("Restore window"));
    assert!(html_max.contains("role=\"banner\""));
    assert!(html_max.contains("role=\"group\""));
    assert!(html_max.contains("Studio Workspace"));

    // 5. Double-click edge cases:
    //    - Secondary pointer button (button = 2) ignored completely.
    //    - Clicks within 400 ms but far apart (> 8 dp) do NOT trigger double-click.
    //    - Clicks within 400 ms from different pointer_id do NOT trigger double-click.
    //    - Out-of-order earlier timestamp is ignored without overwriting prev.
    //    - Matching pointer_id within <= 8 dp and <= 400 ms DOES trigger double-click!
    let s1 = SurfaceId::new(1, 0);
    let mut ev = EventBatchBuf::new();
    push_mouse_down(&mut ev, s1, drag_node, 100_000, (200.0, 16.0), 1, 2); // right-click -> ignored
    push_mouse_down(&mut ev, s1, drag_node, 100_000, (200.0, 16.0), 1, 0); // click 1 -> drag #1
    push_mouse_down(&mut ev, s1, drag_node, 150_000, (260.0, 16.0), 1, 0); // far apart (60 dp) -> drag #2
    push_mouse_down(&mut ev, s1, drag_node, 200_000, (260.0, 16.0), 2, 0); // different pointer_id -> drag #3
    push_mouse_down(&mut ev, s1, drag_node, 180_000, (260.0, 16.0), 2, 0); // out-of-order ts < 200k -> ignored
    push_mouse_down(&mut ev, s1, drag_node, 250_000, (264.0, 19.0), 2, 0); // dist=5 dp, same pid=2 -> double-click!
    let min_btn = surface.store().find_by_test_id("tb-min").expect("tb-min");
    let close_btn = surface.store().find_by_test_id("tb-close").expect("tb-close");
    ev.push_press(SurfaceId::new(1, 0), min_btn, TimestampUs(300_000), 10.0, 10.0);
    ev.push_press(SurfaceId::new(1, 0), close_btn, TimestampUs(310_000), 10.0, 10.0);
    surface.dispatch_events(ev.as_validated());
    let _ = surface.reconcile(FrameId(8));

    assert_eq!(drag_count.get(), 3);
    assert_eq!(max_count.get(), 1);
    assert_eq!(min_count.get(), 1);
    assert_eq!(close_count.get(), 1);

    // 6. Verify classify_window_chrome_hit performs 0 heap allocations over 1,000 queries.
    let excl = [ChromeRect::new(200.0, 4.0, 180.0, 24.0)];
    let input = TitlebarHitTestInput {
        window_width: 1200.0,
        window_height: 800.0,
        insets: TitlebarInsets::platform_preset(PlatformOs::Windows, false),
        is_maximized: false,
        is_resizable: true,
        minimize_rect: Some(ChromeRect::new(1062.0, 0.0, 46.0, 32.0)),
        maximize_rect: Some(ChromeRect::new(1108.0, 0.0, 46.0, 32.0)),
        close_rect: Some(ChromeRect::new(1154.0, 0.0, 46.0, 32.0)),
        interactive_exclusions: &excl,
    };
    let (hits, allocs) = count_allocs(|| {
        let mut snap = 0usize;
        for _ in 0..1_000 {
            if classify_window_chrome_hit(1120.0, 16.0, &input) == WindowChromeHit::MaximizeButton {
                snap += 1;
            }
        }
        snap
    });
    assert_eq!(allocs, 0);
    assert_eq!(hits, 1_000);
}

#[test]
fn window_titlebar_ambient_rtl_disabled_buttons_and_no_maximize_never_swallows_drag() {
    let drag_count = Rc::new(Cell::new(0u32));
    let drag_c = Rc::clone(&drag_count);

    // Ambient Windows + Arabic RTL locale without any explicit TitlebarInsets prop or provider!
    let mut base_store = TraitStore::default();
    base_store.set::<PlatformOs>(PlatformOs::Windows);
    base_store.set::<Locale>(Locale::new("ar-SA"));
    let root_store = ReactiveTraitStore::new_root(base_store);
    let tid_slot: Rc<Cell<Option<LocalSignal<String>>>> = Rc::new(Cell::new(None));
    let tid_cap = Rc::clone(&tid_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(2, 0), move || {
        let dc = Rc::clone(&drag_c);
        let tid_sig = LocalSignal::new("rtl-tb".to_owned());
        tid_cap.set(Some(tid_sig));
        TraitProvider::new(
            root_store.clone(),
            ThemeProvider::builder()
                .children(
                    WindowTitlebar::builder()
                        .title("RTL Window".to_owned())
                        .show_window_controls(true)
                        .test_id(tid_sig)
                        .on_drag_start(move |_| dc.set(dc.get() + 1))
                        .build()
                        .into_any_view(),
                )
                .build(),
        )
    });
    let _ = surface.reconcile(FrameId(1));

    let theme = Theme::default();
    let tb_node = surface.store().find_by_test_id("rtl-tb").expect("rtl-tb");
    // Ambient Windows RTL -> controls on physical LEFT, physical left OS inset suppressed (no 276 dp!).
    {
        let lay = surface.store().try_row::<Layout>(tb_node).unwrap();
        assert_eq!(lay.flex_direction(), FlexDirection::RowReverse);
        assert_eq!(lay.padding_left(), Length::points(theme.spacing.xs));
        assert_eq!(lay.padding_right(), Length::points(theme.spacing.sm));
    }

    // Buttons whose callbacks are None must be disabled.
    for suffix in ["min", "max", "close"] {
        let btn = surface
            .store()
            .find_by_test_id(&format!("rtl-tb-{suffix}"))
            .expect("control button");
        assert!(
            surface.store().try_row::<Interaction>(btn).unwrap().disabled(),
            "button rtl-tb-{suffix} must be disabled when callback is None"
        );
    }

    // Reactive test_id updates propagate to drag band and control buttons without remounting!
    let tid_sig = tid_slot.get().expect("tid signal");
    surface.runtime().run(|| tid_sig.set("renamed-tb".to_owned()));
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(surface.store().find_by_test_id("renamed-tb"), Some(tb_node));
    let drag_node = surface
        .store()
        .find_by_test_id("renamed-tb-drag")
        .expect("renamed-tb-drag");
    assert!(surface.store().find_by_test_id("renamed-tb-max").is_some());

    // When on_toggle_maximize is None, two rapid clicks at the same spot BOTH invoke on_drag_start!
    let s2 = SurfaceId::new(2, 0);
    let mut ev = EventBatchBuf::new();
    push_mouse_down(&mut ev, s2, drag_node, 100_000, (150.0, 12.0), 1, 0);
    push_mouse_down(&mut ev, s2, drag_node, 150_000, (150.0, 12.0), 1, 0);
    surface.dispatch_events(ev.as_validated());
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(
        drag_count.get(),
        2,
        "second click must not be swallowed when on_toggle_maximize is None"
    );
}
