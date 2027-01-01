//! Two real drag handles, one of which can disappear on pickup. Built by contacts.mjs
//! against the workspace artifacts so the backend needs no dependency on the framework.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, SurfaceRuntimeHooks, WebAppSession, remove_active_shell,
    start_surface_app_with_mode,
};
use nativeview_primitives::dnd::{
    Container, DndContainerId, DndEvent, DndItemId, DragDropConfig, DragDropCoordinator, Draggable,
    Handle, ItemDescriptor, Root, Sortable,
};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Interaction, InteractionEvent, TouchAction};
use nativeview_view::{AnyView, Node, ReactiveSurface, Show, table_effect};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
unsafe extern "C" {
    fn record(event: &str);
}

fn size() -> TypedStyle {
    TypedStyle::new().width_px(260.).height_px(140.).flex_shrink(0.)
}

fn board(detach: bool, test: &str) -> AnyView {
    let events = Callback::new(|ev| match ev {
        DndEvent::DragStart { .. } => record("start"),
        DndEvent::DragCancel { .. } => record("cancel"),
        DndEvent::DragEnd { .. } => record("end"),
        _ => {}
    });
    let mut config = DragDropConfig::default();
    if test.starts_with("menu") {
        config.activation.touch_long_press_ms = 600;
    } else if test.starts_with("zero-") {
        config.activation.touch_long_press_ms = 0;
    }
    let coord = DragDropCoordinator::new(config, Some(events));
    let lane = TypedStyle::new().width_px(260.).height_px(300.).flex_col();
    let card = |index: usize| {
        let handle = Show::new(
            move || !detach || index != 0 || !coord.is_dragging(),
            move || Handle::builder().test_id(["first", "other"][index])
                .nv_style(size()).children(AnyView::new(())).build(),
        );
        AnyView::new(Sortable::builder().item_id(["a", "b"][index]).index(index).handle_only(true)
            .label("Card").nv_style(size()).children(AnyView::new(handle)).build())
    };
    let draggable = || Node::new().style(size())
        .with(Draggable::new(|| ItemDescriptor::new(DndItemId::of("a"), DndContainerId::of("lane"), 0, "A")));
    let first = if test.starts_with("zero-") {
        let button = Node::new().style(size()).test_id("first").on_press(|_| record("click"));
        AnyView::new(draggable().child(button))
    } else if test == "menu" {
        AnyView::new(draggable().test_id("first")
            .on_pointer(InteractionEvent::PointerDown, |_| record("down"))
            .on_pointer(InteractionEvent::PointerCancel, |_| record("cancel"))
            .on_pointer(InteractionEvent::PointerMove, |_| record("move"))
            .on_pointer(InteractionEvent::PointerUp, |_| record("up")))
    } else if test == "action" {
        let action = LocalSignal::new(TouchAction::PAN_X);
        AnyView::new(draggable().test_id("first")
            .with(table_effect(move || action.get(), |tx, node, value: &TouchAction| {
                tx.edit::<Interaction>(node).touch_action(*value);
                if *value == TouchAction::NONE {
                    record("write");
                }
            }))
            .on_pointer(InteractionEvent::PointerMove, move |_| {
                if coord.is_dragging() {
                    action.set_if_changed(TouchAction::NONE);
                }
            }))
    } else {
        card(0)
    };
    let cards = Container::builder().container_id("lane").nv_style(lane.clone())
        .children(AnyView::new((first, card(1)))).build();
    let mut page = Node::new().style(lane.clone());
    if test.starts_with("menu") {
        page = page.on_context_menu(|_| record("menu"));
    }
    AnyView::new(Root::builder().coordinator(coord).nv_style(lane)
        .children(AnyView::new(page.child(cards))).build())
}

#[wasm_bindgen]
pub fn mount(detach: bool, gestures: bool, test: String) -> Result<(), JsValue> {
    start_surface_app_with_mode(
        "contacts", DEFAULT_SURFACE_ID, "nv-root", None, false, MountMode::Standalone,
        move |s, backend, vp| {
            // The session gets another backend once it is mounted, and registers again.
            let register = if gestures {
                |registry: &mut WebTableRegistry| {
                    registry.register(nativeview_gestures_web::WebGestureSystem::new());
                }
            } else {
                |_: &mut WebTableRegistry| {}
            };
            let surface = ReactiveSurface::new(s, move || board(detach, &test));
            WebAppSession::new_reactive_surface(s, surface, register, backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    ).map(|_| ())
}

#[wasm_bindgen]
pub fn unmount() {
    remove_active_shell(DEFAULT_SURFACE_ID);
}
