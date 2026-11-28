//! Ergonomic, zero-recomposition drag-and-drop components ([`Draggable`] and [`DropZone`]).
//!
//! Hover and `:drag-over` feedback is expressed declaratively via [`TypedStyle::on_drag_over_with`]
//! (zero reactive drag-over signal hacks), and high-frequency `ondragmove` / `ondragover` listeners
//! are only attached when explicitly requested by the caller.

use dioxus_core::EventHandler;
use dioxus_core_macro::Props;
use nve_dioxus::prelude::*;

use crate::components::interactive::hover_bg;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::{composite, use_theme};

/// Ergonomic draggable container writing directly into the sparse [`DragDrop`] table.
#[component]
pub fn Draggable(
    #[props(default = true)] draggable: bool,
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
    let base_bg = theme.surface.raised;
    let style = TypedStyle::new()
        .flex_col()
        .cursor(if draggable {
            CursorKind::Grab
        } else {
            CursorKind::Default
        })
        .on_hover_with(|p| p.bg(hover_bg(&theme, base_bg)))
        .on_active_with(|p| {
            if draggable {
                p.cursor(CursorKind::Grabbing)
            } else {
                p
            }
        })
        .merge_opt(nve_style.as_ref());

    if let Some(on_move) = ondragmove {
        rsx! {
            view {
                id: id,
                test_id: test_id,
                accessibility_label: accessibility_label,
                draggable: draggable,
                drop_effect: DropEffectAttr(drop_effect),
                drag_mime: drag_mime,
                drag_data: drag_data,
                nve_style: style,
                ondragstart: move |ev| {
                    if let Some(ref cb) = ondragstart {
                        cb.call(ev);
                    }
                },
                ondragmove: move |ev| on_move.call(ev),
                ondragend: move |ev| {
                    if let Some(ref cb) = ondragend {
                        cb.call(ev);
                    }
                },
                {children}
            }
        }
    } else {
        rsx! {
            view {
                id: id,
                test_id: test_id,
                accessibility_label: accessibility_label,
                draggable: draggable,
                drop_effect: DropEffectAttr(drop_effect),
                drag_mime: drag_mime,
                drag_data: drag_data,
                nve_style: style,
                ondragstart: move |ev| {
                    if let Some(ref cb) = ondragstart {
                        cb.call(ev);
                    }
                },
                ondragend: move |ev| {
                    if let Some(ref cb) = ondragend {
                        cb.call(ev);
                    }
                },
                {children}
            }
        }
    }
}

/// Ergonomic drop target container with declarative `:drag-over` highlight (zero recomposition).
#[component]
pub fn DropZone(
    #[props(default = DragAcceptMask::ALL)] accept: DragAcceptMask,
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
    let base_bg = theme.surface.subtle;
    let drag_bg = composite(theme.state.hover, theme.surface.raised);
    let drag_border = theme.border.focus;

    let style = TypedStyle::new()
        .flex_col()
        .padding(theme.spacing.lg)
        .gap(theme.spacing.sm)
        .surface(TypedSurfaceStyle {
            background: base_bg,
            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
            border_color: theme.border.default,
            border_radius: theme.radius.lg,
            opacity: 1.0,
            box_shadow: None,
        })
        .on_drag_over_with(|p| p.bg(drag_bg).border(2.0, drag_border))
        .merge_opt(nve_style.as_ref());

    if let Some(on_over) = ondragover {
        rsx! {
            view {
                id: id,
                test_id: test_id,
                accessibility_label: accessibility_label,
                drop_accept: DropAccept(accept),
                drop_effect: DropEffectAttr(drop_effect),
                nve_style: style,
                ondragenter: move |ev| {
                    if let Some(ref cb) = ondragenter {
                        cb.call(ev);
                    }
                },
                ondragover: move |ev| on_over.call(ev),
                ondragleave: move |ev| {
                    if let Some(ref cb) = ondragleave {
                        cb.call(ev);
                    }
                },
                ondrop: move |ev| {
                    if let Some(ref cb) = ondrop {
                        cb.call(ev);
                    }
                },
                {children}
            }
        }
    } else {
        rsx! {
            view {
                id: id,
                test_id: test_id,
                accessibility_label: accessibility_label,
                drop_accept: DropAccept(accept),
                drop_effect: DropEffectAttr(drop_effect),
                nve_style: style,
                ondragenter: move |ev| {
                    if let Some(ref cb) = ondragenter {
                        cb.call(ev);
                    }
                },
                ondragleave: move |ev| {
                    if let Some(ref cb) = ondragleave {
                        cb.call(ev);
                    }
                },
                ondrop: move |ev| {
                    if let Some(ref cb) = ondrop {
                        cb.call(ev);
                    }
                },
                {children}
            }
        }
    }
}
