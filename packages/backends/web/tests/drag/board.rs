//! Two real drag handles, one of which can disappear on pickup. Built by contacts.mjs
//! against the workspace artifacts so the backend needs no dependency on the framework.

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
    if test == "menu" {
        config.activation.touch_long_press_ms = 600;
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
    let first = if test == "action" {
        let action = LocalSignal::new(TouchAction::PAN_X);
        AnyView::new(Node::new().style(size()).test_id("first")
            .with(Draggable::new(|| ItemDescriptor::new(DndItemId::of("a"), DndContainerId::of("lane"), 0, "A")))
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
    if test == "menu" {
        page = page.on_context_menu(|_| record("menu"));
    }
    AnyView::new(Root::builder().coordinator(coord).nv_style(lane)
        .children(AnyView::new(page.child(cards))).build())
}

#[wasm_bindgen]
pub fn mount(detach: bool, gestures: bool, test: String) -> Result<(), JsValue> {
    start_surface_app_with_mode(
        "contacts", DEFAULT_SURFACE_ID, "nv-root", None, false, MountMode::Standalone,
        move |s, mut backend, vp| {
            if gestures {
                let _ = nativeview_gestures_web::install_gestures_web(&mut backend);
            }
            let surface = ReactiveSurface::new(s, move || board(detach, &test));
            WebAppSession::new_reactive_surface(s, surface, |_| {}, backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    ).map(|_| ())
}

#[wasm_bindgen]
pub fn unmount() {
    remove_active_shell(DEFAULT_SURFACE_ID);
}
