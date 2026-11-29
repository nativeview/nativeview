//! Ergonomic, zero-recomposition drag-and-drop components ([`Draggable`] and [`DropZone`]).
//!
//! Hover and `:drag-over` feedback is expressed declaratively via [`TypedStyle::on_drag_over_with`]
//! (zero reactive drag-over signal hacks), and each `ondrag*` / `ondrop` listener is attached ONLY
//! when explicitly provided by the caller and the node is active.

use dioxus_core::{Attribute, EventHandler};
use dioxus_core_macro::Props;
use nve_dioxus::dioxus_elements::events as nve_events;
use nve_dioxus::prelude::*;

use crate::components::interactive::hover_bg;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::{composite, use_theme};

/// Ergonomic draggable container writing directly into the sparse [`DragDrop`] table.
#[component]
pub fn Draggable(
    #[props(default = true)] draggable: bool,
    #[props(default = false)] disabled: bool,
    #[props(default)] drag_mime: Option<String>,
    #[props(default)] drag_data: Option<String>,
    #[props(default = DropEffect::Move)] drop_effect: DropEffect,
    #[props(default)] id: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] ondragstart: Option<EventHandler<DragEvent>>,
    #[props(default)] ondragmove: Option<EventHandler<DragEvent>>,
    #[props(default)] ondragend: Option<EventHandler<DragEvent>>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let active = draggable && !disabled;
    let base_bg = theme.surface.raised;
    let style = TypedStyle::new()
        .flex_col()
        .cursor(if disabled {
            CursorKind::NotAllowed
        } else if active {
            CursorKind::Grab
        } else {
            CursorKind::Default
        })
        .on_hover_with(|p| {
            if disabled {
                p
            } else {
                p.bg(hover_bg(&theme, base_bg))
            }
        })
        .on_active_with(|p| {
            if active {
                p.cursor(CursorKind::Grabbing)
            } else {
                p
            }
        })
        .merge_opt(nve_style.as_ref());

    let mut listeners: Vec<Attribute> = Vec::new();
    if active {
        if let Some(cb) = ondragstart {
            listeners.push(nve_events::ondragstart(move |ev| cb.call(ev)));
        }
        if let Some(cb) = ondragmove {
            listeners.push(nve_events::ondragmove(move |ev| cb.call(ev)));
        }
        if let Some(cb) = ondragend {
            listeners.push(nve_events::ondragend(move |ev| cb.call(ev)));
        }
    }

    rsx! {
        view {
            id: id,
            test_id: test_id,
            accessibility_label: accessibility_label,
            disabled: disabled,
            draggable: active,
            drop_effect: DropEffectAttr(drop_effect),
            drag_mime: drag_mime,
            drag_data: drag_data,
            nve_style: style,
            ..listeners,
            {children}
        }
    }
}

/// Ergonomic drop target container with declarative `:drag-over` highlight (zero recomposition).
#[component]
pub fn DropZone(
    #[props(default = DragAcceptMask::ALL)] accept: DragAcceptMask,
    #[props(default = false)] disabled: bool,
    #[props(default = DropEffect::Copy)] drop_effect: DropEffect,
    #[props(default)] id: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] ondragenter: Option<EventHandler<DragEvent>>,
    #[props(default)] ondragover: Option<EventHandler<DragEvent>>,
    #[props(default)] ondragleave: Option<EventHandler<DragEvent>>,
    #[props(default)] ondrop: Option<EventHandler<DragEvent>>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let effective_accept = if disabled { DragAcceptMask::EMPTY } else { accept };
    let active = !effective_accept.is_empty();
    let base_bg = theme.surface.subtle;
    let drag_bg = composite(theme.state.hover, theme.surface.raised);
    let drag_border = theme.border.focus;

    let style = TypedStyle::new()
        .flex_col()
        .padding(theme.spacing.lg)
        .gap(theme.spacing.sm)
        .surface(TypedSurfaceStyle {
            background: base_bg,
            // 2px in every state so drag-over recolors without shifting the drop zone's content.
            border_width: 2.0,
            border_color: theme.border.default,
            border_radius: theme.radius.lg,
            opacity: if disabled { 0.5 } else { 1.0 },
            box_shadow: None,
        })
        .on_drag_over_with(|p| p.bg(drag_bg).border_color(drag_border))
        .merge_opt(nve_style.as_ref());

    let mut listeners: Vec<Attribute> = Vec::new();
    if active {
        if let Some(cb) = ondragenter {
            listeners.push(nve_events::ondragenter(move |ev| cb.call(ev)));
        }
        if let Some(cb) = ondragover {
            listeners.push(nve_events::ondragover(move |ev| cb.call(ev)));
        }
        if let Some(cb) = ondragleave {
            listeners.push(nve_events::ondragleave(move |ev| cb.call(ev)));
        }
        if let Some(cb) = ondrop {
            listeners.push(nve_events::ondrop(move |ev| cb.call(ev)));
        }
    }

    rsx! {
        view {
            id: id,
            test_id: test_id,
            accessibility_label: accessibility_label,
            disabled: disabled,
            drop_accept: DropAccept(effective_accept),
            drop_effect: DropEffectAttr(drop_effect),
            nve_style: style,
            ..listeners,
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Theme, ThemeProvider};
    use nve_abi::{DragDropEvent, FrameId, SurfaceId};
    use nve_backend_headless::HeadlessBackend;
    use nve_dioxus::DioxusSurface;
    use nve_layout::LaidOutScene;
    use nve_tables::semantics_query::SemanticTree;
    use nve_tables::tables::DragDrop;

    #[test]
    fn draggable_and_drop_zone_attach_only_provided_listeners_and_respect_empty_accept() {
        #[component]
        fn Harness() -> Element {
            rsx! {
                ThemeProvider {
                    theme: Theme::default(),
                    Draggable {
                        test_id: Some("drag-off".to_owned()),
                        draggable: false,
                        ondragstart: move |_| {},
                        ondragend: move |_| {},
                        text { "Off" }
                    }
                    Draggable {
                        test_id: Some("drag-disabled".to_owned()),
                        draggable: true,
                        disabled: true,
                        ondragstart: move |_| {},
                        text { "Disabled" }
                    }
                    Draggable {
                        test_id: Some("drag-start-only".to_owned()),
                        draggable: true,
                        ondragstart: move |_| {},
                        text { "StartOnly" }
                    }
                    DropZone {
                        test_id: Some("zone-empty".to_owned()),
                        accept: DragAcceptMask::EMPTY,
                        ondrop: move |_| {},
                        text { "Empty" }
                    }
                    DropZone {
                        test_id: Some("zone-drop-only".to_owned()),
                        accept: DragAcceptMask::FILES,
                        ondrop: move |_| {},
                        text { "Files" }
                    }
                }
            }
        }

        let mut surface = DioxusSurface::new(SurfaceId::ROOT, Harness);
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        let store = surface.store();

        let drag_off = SemanticTree::new(store).get_by_test_id("drag-off").unwrap_or_else(|e| panic!("{e}"));
        let off_row = store.try_row::<DragDrop>(drag_off).expect("drag row");
        assert!(!off_row.draggable());
        assert!(off_row.listeners().is_empty(), "draggable=false must attach 0 source listeners");

        let drag_dis = SemanticTree::new(store).get_by_test_id("drag-disabled").unwrap_or_else(|e| panic!("{e}"));
        let dis_row = store.try_row::<DragDrop>(drag_dis).expect("disabled row");
        assert!(!dis_row.draggable());
        assert!(dis_row.listeners().is_empty(), "disabled draggable must attach 0 source listeners");

        let drag_only = SemanticTree::new(store).get_by_test_id("drag-start-only").unwrap_or_else(|e| panic!("{e}"));
        let only_row = store.try_row::<DragDrop>(drag_only).expect("start-only row");
        assert!(only_row.draggable());
        assert!(only_row.listeners().contains(DragDropEvent::DragStart));
        assert!(!only_row.listeners().contains(DragDropEvent::DragMove));
        assert!(!only_row.listeners().contains(DragDropEvent::DragEnd));

        let zone_empty = SemanticTree::new(store).get_by_test_id("zone-empty").unwrap_or_else(|e| panic!("{e}"));
        let empty_row = store.try_row::<DragDrop>(zone_empty).expect("empty zone row");
        assert!(empty_row.accept().is_empty());
        assert!(empty_row.listeners().is_empty(), "accept=EMPTY must attach 0 drop listeners");
        assert!(!LaidOutScene::<nve_layout::TaffyStoreLayout>::is_drop_target(store, zone_empty));

        let zone_files = SemanticTree::new(store).get_by_test_id("zone-drop-only").unwrap_or_else(|e| panic!("{e}"));
        let files_row = store.try_row::<DragDrop>(zone_files).expect("files zone row");
        assert_eq!(files_row.accept(), DragAcceptMask::FILES);
        assert!(files_row.listeners().contains(DragDropEvent::Drop));
        assert!(!files_row.listeners().contains(DragDropEvent::DragEnter));
        assert!(!files_row.listeners().contains(DragDropEvent::DragOver));
        assert!(!files_row.listeners().contains(DragDropEvent::DragLeave));
        assert!(LaidOutScene::<nve_layout::TaffyStoreLayout>::is_drop_target(store, zone_files));
    }
}
