//! Ergonomic, zero-recomposition drag-and-drop components ([`Draggable`] and [`DropZone`]).
//!
//! Hover and `:drag-over` feedback is expressed declaratively via [`TypedStyle::on_drag_over_with`]
//! (zero reactive drag-over signal hacks), and each `drag*` / `drop` listener is attached ONLY
//! when explicitly provided by the caller and the node is active.

use std::rc::Rc;

use nativeview_abi::DragDropEvent;
use nativeview_reactive::CopyProp;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{CursorKind, DragAcceptMask, DragDrop, DropEffect};
use nativeview_view::{
    component, AnyView, AriaProps, DragProps, EventListener, ModifierList, Node, OptProp,
    OptTextProp, Prop, TypedEventModifier, View,
};

use crate::components::interactive::{hover_bg, InteractionProps};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::{composite, use_theme};

/// Ergonomic draggable container writing directly into the sparse [`DragDrop`] table.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Draggable(
    #[prop(default = true)] draggable: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] drag_mime: OptTextProp,
    #[prop(default)] drag_data: OptTextProp,
    #[prop(default = DropEffect::Move)] drop_effect: Prop<DropEffect>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional, strip_option)] ondragstart: Option<EventListener>,
    #[prop(optional, strip_option)] ondragmove: Option<EventListener>,
    #[prop(optional, strip_option)] ondragend: Option<EventListener>,
    children: AnyView,
) -> impl View {
    let draggable = draggable.into_copy();
    let disabled = disabled.into_copy();
    let nv_style = nv_style.into_copy();
    let active = CopyProp::from_derived(move || draggable.get() && !disabled.get());

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(AriaProps::new().label(accessibility_label))
        .with(InteractionProps::new().disabled(disabled))
        .with(
            DragProps::new()
                .draggable(active)
                .drop_effect(drop_effect)
                .drag_mime(drag_mime)
                .drag_data(drag_data),
        )
        .style(move || {
            let theme = use_theme();
            let dis = disabled.get();
            let is_active = active.get();
            let base_bg = theme.surface.raised;
            TypedStyle::new()
                .flex_col()
                .cursor(if dis {
                    CursorKind::NotAllowed
                } else if is_active {
                    CursorKind::Grab
                } else {
                    CursorKind::Default
                })
                .on_hover_with(|p| {
                    if dis {
                        p
                    } else {
                        p.bg(hover_bg(&theme, base_bg))
                    }
                })
                .on_active_with(|p| {
                    if is_active {
                        p.cursor(CursorKind::Grabbing)
                    } else {
                        p
                    }
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .with(with);

    if let Some(cb) = ondragstart {
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::DragStart,
            listener: Rc::clone(&cb),
        });
    }
    if let Some(cb) = ondragmove {
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::DragMove,
            listener: Rc::clone(&cb),
        });
    }
    if let Some(cb) = ondragend {
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::DragEnd,
            listener: Rc::clone(&cb),
        });
    }

    node.child(children)
}

/// Ergonomic drop target container with declarative `:drag-over` highlight (zero recomposition).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DropZone(
    #[prop(default = DragAcceptMask::ALL)] accept: Prop<DragAcceptMask>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = DropEffect::Copy)] drop_effect: Prop<DropEffect>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional, strip_option)] ondragenter: Option<EventListener>,
    #[prop(optional, strip_option)] ondragover: Option<EventListener>,
    #[prop(optional, strip_option)] ondragleave: Option<EventListener>,
    #[prop(optional, strip_option)] ondrop: Option<EventListener>,
    children: AnyView,
) -> impl View {
    let accept = accept.into_copy();
    let disabled = disabled.into_copy();
    let nv_style = nv_style.into_copy();
    let effective_accept = CopyProp::from_derived(move || {
        if disabled.get() {
            DragAcceptMask::EMPTY
        } else {
            accept.get()
        }
    });
    let active = CopyProp::from_derived(move || !effective_accept.get().is_empty());

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(AriaProps::new().label(accessibility_label))
        .with(InteractionProps::new().disabled(disabled))
        .with(
            DragProps::new()
                .accept(effective_accept)
                .drop_effect(drop_effect),
        )
        .style(move || {
            let theme = use_theme();
            let dis = disabled.get();
            let base_bg = theme.surface.subtle;
            let drag_bg = composite(theme.state.hover, theme.surface.raised);
            let drag_border = theme.border.focus;
            TypedStyle::new()
                .flex_col()
                .padding(theme.spacing.lg)
                .gap(theme.spacing.sm)
                .surface(TypedSurfaceStyle {
                    background: base_bg,
                    border_width: 2.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.lg,
                    opacity: if dis { 0.5 } else { 1.0 },
                    box_shadow: None,
                })
                .on_drag_over_with(|p| p.bg(drag_bg).border_color(drag_border))
                .merge_opt(nv_style.get().as_ref())
        })
        .with(with);

    if let Some(cb) = ondragenter {
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::DragEnter,
            listener: Rc::clone(&cb),
        });
    }
    if let Some(cb) = ondragover {
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::DragOver,
            listener: Rc::clone(&cb),
        });
    }
    if let Some(cb) = ondragleave {
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::DragLeave,
            listener: Rc::clone(&cb),
        });
    }
    if let Some(cb) = ondrop {
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::Drop,
            listener: Rc::clone(&cb),
        });
    }

    node.child(children)
}

#[cfg(all(test, feature = "overlays"))]
mod tests {
    use std::rc::Rc;

    use nativeview_abi::{DragDropEvent, FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_layout::LaidOutScene;
    use nativeview_tables::tables::DragDrop;
    use nativeview_tables::TestIdExt;
    use nativeview_view::{view, ReactiveSurface};

    use super::*;
    use crate::theme::{Theme, ThemeProvider};

    #[test]
    fn draggable_and_drop_zone_attach_only_provided_listeners_and_respect_empty_accept() {
        let noop: EventListener = Rc::new(|_| {});
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let n1 = Rc::clone(&noop);
            let n2 = Rc::clone(&noop);
            let n3 = Rc::clone(&noop);
            let n4 = Rc::clone(&noop);
            let n5 = Rc::clone(&noop);
            let n6 = Rc::clone(&noop);
            view! {
                ThemeProvider(theme: Theme::default()) {
                    Draggable(
                        test_id: "drag-off",
                        draggable: false,
                        ondragstart: n1,
                        ondragend: n2,
                    ) { Text("Off") }
                    Draggable(
                        test_id: "drag-disabled",
                        draggable: true,
                        disabled: true,
                        ondragstart: n3,
                    ) { Text("Disabled") }
                    Draggable(
                        test_id: "drag-start-only",
                        draggable: true,
                        ondragstart: n4,
                    ) { Text("StartOnly") }
                    DropZone(
                        test_id: "zone-empty",
                        accept: DragAcceptMask::EMPTY,
                        ondrop: n5,
                    ) { Text("Empty") }
                    DropZone(
                        test_id: "zone-drop-only",
                        accept: DragAcceptMask::FILES,
                        ondrop: n6,
                    ) { Text("Files") }
                }
            }
        });

        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        let store = surface.store();

        let drag_off = store
            .get_by_test_id("drag-off")
            .unwrap_or_else(|e| panic!("{e}"));
        let off_row = store.try_row::<DragDrop>(drag_off).expect("drag row");
        assert!(!off_row.draggable());
        assert!(
            off_row.listeners().is_empty(),
            "draggable=false must attach 0 source listeners"
        );

        let drag_dis = store
            .get_by_test_id("drag-disabled")
            .unwrap_or_else(|e| panic!("{e}"));
        let dis_row = store.try_row::<DragDrop>(drag_dis).expect("disabled row");
        assert!(!dis_row.draggable());
        assert!(
            dis_row.listeners().is_empty(),
            "disabled draggable must attach 0 source listeners"
        );

        let drag_only = store
            .get_by_test_id("drag-start-only")
            .unwrap_or_else(|e| panic!("{e}"));
        let only_row = store
            .try_row::<DragDrop>(drag_only)
            .expect("start-only row");
        assert!(only_row.draggable());
        assert!(only_row.listeners().contains(DragDropEvent::DragStart));
        assert!(!only_row.listeners().contains(DragDropEvent::DragMove));
        assert!(!only_row.listeners().contains(DragDropEvent::DragEnd));

        let zone_empty = store
            .get_by_test_id("zone-empty")
            .unwrap_or_else(|e| panic!("{e}"));
        let empty_row = store
            .try_row::<DragDrop>(zone_empty)
            .expect("empty zone row");
        assert!(empty_row.accept().is_empty());
        assert!(
            empty_row.listeners().is_empty(),
            "accept=EMPTY must attach 0 drop listeners"
        );
        assert!(
            !LaidOutScene::<nativeview_layout::TaffyStoreLayout>::is_drop_target(store, zone_empty)
        );

        let zone_files = store
            .get_by_test_id("zone-drop-only")
            .unwrap_or_else(|e| panic!("{e}"));
        let files_row = store
            .try_row::<DragDrop>(zone_files)
            .expect("files zone row");
        assert_eq!(files_row.accept(), DragAcceptMask::FILES);
        assert!(files_row.listeners().contains(DragDropEvent::Drop));
        assert!(!files_row.listeners().contains(DragDropEvent::DragEnter));
        assert!(!files_row.listeners().contains(DragDropEvent::DragOver));
        assert!(!files_row.listeners().contains(DragDropEvent::DragLeave));
        assert!(
            LaidOutScene::<nativeview_layout::TaffyStoreLayout>::is_drop_target(store, zone_files)
        );
    }
}
