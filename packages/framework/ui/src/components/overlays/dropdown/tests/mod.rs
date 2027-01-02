#[cfg(not(target_arch = "wasm32"))]
mod skia;

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, LayoutEvent, LayoutEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{HostToolkit, ReducedMotion, TraitStore};
use nativeview_reactive::Signal;
use nativeview_store::Length;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Layout, Scroll};
use nativeview_test_support::text::{TextScope, subtree_texts};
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

/// A menu with more items than there is room for shows it: they fade at the edge, and the border and the background
/// of the panel do not.
#[test]
fn the_items_of_a_long_menu_fade_inside_the_panel() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let items: Vec<_> = (0..40).map(|at| MenuItem::new(format!("{at}"), format!("Item {at}"))).collect();
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                DropdownMenu(open: true, trigger_label: "Actions", test_id: "long-dd", items: items)
            }
        }
    });
    surface.commit_to(FrameId(1), &mut HeadlessBackend::new()).unwrap();
    let store = surface.store();
    let panel = store.find_by_test_id("long-dd-menu").unwrap();
    let list = store.parent(store.find_by_test_id("long-dd-item-0").unwrap()).unwrap();
    let fade = |node| store.try_row::<Scroll>(node).map_or(0.0, |scroll| scroll.fading_edge_length());
    assert_eq!((store.parent(list), fade(panel)), (Some(panel), 0.0));
    assert!(fade(list) > 0.0);
    let (panel, list) = (store.try_row::<Layout>(panel).unwrap(), store.try_row::<Layout>(list).unwrap());
    assert_eq!((panel.padding_top(), list.padding_top()), (Length::points(0.0), Length::points(4.0)), "nothing is cut off above the edge");
}

/// An app can change its language while a menu is open.
#[test]
fn a_heading_in_an_open_menu_follows_its_label() {
    let made: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let slot = Rc::clone(&made);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let is_german = Signal::new(false);
        slot.set(Some(is_german));
        let items = move || {
            let (heading, item) = if is_german.get() { ("Anzeigen", "Betrag") } else { ("Show", "Amount") };
            vec![MenuItem::heading_id("show", heading), MenuItem::new("amount", item)]
        };
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                DropdownMenu(open: true, trigger_label: "Fields", test_id: "fields", items: items)
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    let mut says = |surface: &mut ReactiveSurface, frame| {
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        let menu = surface.store().find_by_test_id("fields-menu").unwrap();
        subtree_texts(surface.store(), menu, TextScope::All)
    };
    assert_eq!(says(&mut surface, 1), ["Show", "Amount"]);
    surface.runtime().run(|| made.get().unwrap().set(true));
    assert_eq!(says(&mut surface, 2), ["Anzeigen", "Betrag"]);
}
