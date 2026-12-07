//! Integration, zero-remount, zero-alloc, and Web SSR tests for frameless desktop titlebar
//! chrome: `classify_window_chrome_hit` (Windows 11 Snap Layouts `HTMAXBUTTON`, resize borders,
//! interactive exclusions), `TitlebarInsets` (`TraitKey`), `TitlebarInsetsProvider`, and
//! `WindowTitlebar`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_web::WebBackend;
use nativeview_interop::traits::{
    classify_window_chrome_hit, ChromeRect, PlatformOs, ReactiveTraitStore, TitlebarHitTestInput,
    TitlebarInsets, TraitStore, WindowChromeHit, MACOS_TRAFFIC_LIGHTS_WIDTH_DP,
    WINDOWS_CAPTION_CONTROLS_WIDTH_DP,
};
use nativeview_reactive::{on_cleanup, LocalSignal};
use nativeview_store::Length;
use nativeview_tables::tables::Layout;
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::{ThemeProvider, TitlebarInsetsProvider, WindowTitlebar};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text, TraitProvider};

#[test]
fn window_titlebar_adapts_safe_insets_without_remounts_handles_drag_double_click_and_zero_allocs() {
    let cleanup_count = Rc::new(Cell::new(0u32));
    let drag_count = Rc::new(Cell::new(0u32));
    let max_count = Rc::new(Cell::new(0u32));
    let min_count = Rc::new(Cell::new(0u32));
    let close_count = Rc::new(Cell::new(0u32));
    let insets_slot: Rc<Cell<Option<LocalSignal<TitlebarInsets>>>> = Rc::new(Cell::new(None));

    let clean_c = Rc::clone(&cleanup_count);
    let drag_c = Rc::clone(&drag_count);
    let max_c = Rc::clone(&max_count);
    let min_c = Rc::clone(&min_count);
    let close_c = Rc::clone(&close_count);
    let insets_cap = Rc::clone(&insets_slot);
    let root_store = ReactiveTraitStore::new_root(TraitStore::default());

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let ins_sig = LocalSignal::new(TitlebarInsets::platform_preset(PlatformOs::MacOs, false));
        insets_cap.set(Some(ins_sig));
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
                                .show_window_controls(true)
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

    let tb_node = surface.store().find_by_test_id("tb").expect("tb node");
    let lead_id = surface.store().find_by_test_id("tb-lead").expect("tb-lead");
    assert_eq!(
        surface.store().try_row::<Layout>(tb_node).unwrap().padding_left(),
        Length::points(MACOS_TRAFFIC_LIGHTS_WIDTH_DP),
        "macOS preset must reserve traffic-light leading inset"
    );

    // Switch live insets to Windows 11 RTL -> updates padding in place with ZERO remounts!
    let ins_sig = insets_slot.get().expect("insets signal");
    surface.runtime().run(|| {
        ins_sig.set(TitlebarInsets::platform_preset(PlatformOs::Windows, true));
    });
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(surface.store().find_by_test_id("tb-lead"), Some(lead_id));
    assert_eq!(cleanup_count.get(), 0);
    assert_eq!(
        surface.store().try_row::<Layout>(tb_node).unwrap().padding_left(),
        Length::points(WINDOWS_CAPTION_CONTROLS_WIDTH_DP),
        "RTL Windows preset must mirror caption cluster inset to leading edge"
    );

    // Single primary pointer-down on drag band starts drag; rapid second pointer-down toggles maximize!
    let drag_node = surface.store().find_by_test_id("tb-drag").expect("tb-drag");
    let mut ev = EventBatchBuf::new();
    ev.push_pointer_ex(
        SurfaceId::new(1, 0),
        drag_node,
        TimestampUs(100_000),
        InteractionEvent::PointerDown,
        200.0,
        16.0,
        1,
        1,
        NV_POINTER_TYPE_MOUSE,
        EventFlags::EMPTY,
    );
    ev.push_pointer_ex(
        SurfaceId::new(1, 0),
        drag_node,
        TimestampUs(250_000),
        InteractionEvent::PointerDown,
        200.0,
        16.0,
        1,
        1,
        NV_POINTER_TYPE_MOUSE,
        EventFlags::EMPTY,
    );
    let min_btn = surface.store().find_by_test_id("tb-min").expect("tb-min");
    let close_btn = surface.store().find_by_test_id("tb-close").expect("tb-close");
    ev.push_press(SurfaceId::new(1, 0), min_btn, TimestampUs(300_000), 10.0, 10.0);
    ev.push_press(SurfaceId::new(1, 0), close_btn, TimestampUs(310_000), 10.0, 10.0);
    surface.dispatch_events(ev.as_validated());
    let _ = surface.reconcile(FrameId(3));

    assert_eq!(drag_count.get(), 1);
    assert_eq!(max_count.get(), 1);
    assert_eq!(min_count.get(), 1);
    assert_eq!(close_count.get(), 1);

    // Verify Web SSR emits banner + group roles + title.
    let html = WebBackend::new().render_html(surface.store());
    assert!(html.contains("role=\"banner\""));
    assert!(html.contains("role=\"group\""));
    assert!(html.contains("Studio Workspace"));

    // Verify classify_window_chrome_hit performs 0 heap allocations over 1,000 queries.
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
