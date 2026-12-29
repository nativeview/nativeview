use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, LayoutEvent, LayoutEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{HostToolkit, ReducedMotion, TraitStore};
use nativeview_reactive::Signal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Layout;
use nativeview_view::{ReactiveSurface, TraitProvider, view};
use nativeview_web_html_web::register_web_html_systems;

use super::{DropdownMenu, MenuItem};
use crate::positioning::{Placement, PositionOptions, Viewport};
use crate::theme::{Theme, ThemeProvider};

/// Regression for Wave 6E P1 #1: `DropdownMenu` must keep `trigger_rect` latched while
/// `motion.is_mounted()` is true during exit animation (and on rapid close-then-reopen mid-exit),
/// while registering zero `LayoutEvent::Layout` listeners before opening.
#[test]
fn dropdown_keeps_trigger_rect_latched_during_exit_and_rapid_reopen() {
    let mut base_traits = TraitStore::new();
    let _ = base_traits.set::<HostToolkit>(HostToolkit::Skia);
    let _ = base_traits.set::<ReducedMotion>(false);
    let traits = ReactiveTraitStore::new_root(base_traits);

    let open_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let open_slot_init = Rc::clone(&open_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = Signal::new(false);
        open_slot_init.set(Some(open));
        TraitProvider::new(
            traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    DropdownMenu(
                        open: open,
                        trigger_label: "Actions",
                        test_id: "exit-dd",
                        viewport: Viewport::new(800.0, 260.0),
                        position_options: PositionOptions::new(Placement::BottomStart).with_offset(4.0),
                        items: vec![
                            MenuItem::new("edit", "Edit"),
                            MenuItem::new("delete", "Delete"),
                        ],
                        on_open_change: move |next: bool| open.set(next),
                    )
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());

    let mut frame = 1u64;
    let mut sync = |surface: &mut ReactiveSurface, headless: &mut HeadlessBackend, web: &mut WebBackend| -> String {
        surface.commit_to(FrameId(frame), headless).unwrap();
        frame += 1;
        web.commit(surface.store(), surface.last_changes()).unwrap();
        web.render_ssr(surface.store()).html
    };
    let has_layout_listener = |surface: &ReactiveSurface, node| {
        surface
            .store()
            .try_row::<Layout>(node)
            .is_some_and(|l| l.listeners().contains(LayoutEvent::Layout))
    };

    // 1. Closed at mount: zero `LayoutEvent::Layout` listener on the trigger, no menu panel.
    let _ = sync(&mut surface, &mut headless, &mut web);
    let open = open_slot.get().expect("open signal initialized");
    let trig = surface.store().find_by_test_id("exit-dd-trigger").expect("trigger");
    assert!(
        !has_layout_listener(&surface, trig),
        "closed DropdownMenu trigger must not register a LayoutEvent::Layout observer"
    );
    assert!(surface.store().find_by_test_id("exit-dd-menu").is_none());

    // 2. Open menu: trigger subscribes to LayoutEvent::Layout; deliver a near-bottom trigger rect
    // (y=200 in 260px viewport -> flips from BottomStart to TopStart!).
    surface.run_in_runtime(|| open.set(true));
    let _ = sync(&mut surface, &mut headless, &mut web);
    assert!(has_layout_listener(&surface, trig));
    let mut batch = EventBatchBuf::new();
    batch.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: trig,
        timestamp: TimestampUs(1),
        x: 120.0,
        y: 200.0,
        width: 90.0,
        height: 32.0,
    });
    surface.dispatch_events(batch.as_validated());
    let html_open = sync(&mut surface, &mut headless, &mut web);
    assert!(
        html_open.contains("data-placement=\"top-start\""),
        "live trigger_rect near bottom edge must flip menu placement to top-start: {html_open}"
    );

    // 3. Close menu (`open = false`): exit motion keeps `motion.is_mounted() == true` on frame 1.
    // `trigger_rect` MUST stay subscribed and latched (placement must NOT snap back to bottom-start).
    surface.run_in_runtime(|| open.set(false));
    let html_exiting = sync(&mut surface, &mut headless, &mut web);
    assert!(
        surface.store().find_by_test_id("exit-dd-menu").is_some(),
        "exiting DropdownMenu must remain mounted during exit motion"
    );
    assert!(
        has_layout_listener(&surface, trig),
        "trigger_rect observer must stay active while DropdownMenu exit motion is mounted"
    );
    assert!(
        html_exiting.contains("data-placement=\"top-start\""),
        "closing DropdownMenu mid-exit must not wipe trigger_rect and flip placement: {html_exiting}"
    );

    // 4. Rapid close-then-reopen mid-exit keeps placement latched without losing trigger_rect.
    surface.run_in_runtime(|| open.set(true));
    let html_reopened = sync(&mut surface, &mut headless, &mut web);
    assert!(has_layout_listener(&surface, trig));
    assert!(
        html_reopened.contains("data-placement=\"top-start\""),
        "reopening mid-exit must preserve live trigger_rect placement: {html_reopened}"
    );
}
