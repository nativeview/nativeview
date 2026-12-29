//! Compact structural action strip beneath the Elements search bar, verifying status pill,
//! and dismissible rollback explanation banner.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::SourcePlacement;
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap};
use nativeview_view::{Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;

/// Shared keyboard-accessible guarded chip button used by the toolbar Undo/Redo controls and the
/// Elements structural action strip.
#[allow(clippy::too_many_arguments)]
pub(crate) fn guarded_chip<P: Fn() -> DevToolsPalette + Copy + 'static>(
    test_id: &'static str,
    label: &'static str,
    a11y_label: &'static str,
    destructive: bool,
    pad: (f32, f32, f32, f32),
    enabled: impl Fn() -> bool + Clone + 'static,
    pal: P,
    on_press: impl Fn() + Clone + 'static,
) -> impl View {
    let (px, py, radius, font_size) = pad;
    let en_run = enabled.clone();
    let run = move || {
        if untrack(&en_run) {
            on_press();
        }
    };
    let node = Node::new().test_id(test_id).style(move || {
        let p = pal();
        let ok = enabled();
        let fg = if !ok {
            p.text_muted
        } else if destructive {
            p.error
        } else {
            p.text
        };
        let border = if ok && destructive { p.error } else { p.border };
        let bg = if ok && destructive {
            p.error_bg
        } else if ok {
            p.bg_elevated
        } else {
            p.bg_subtle
        };
        let base = TypedStyle::new()
            .cursor(if ok {
                CursorKind::Pointer
            } else {
                CursorKind::Default
            })
            .padding_xy(px, py)
            .border_radius(radius)
            .border_width(1.0)
            .border_color(border)
            .bg(bg)
            .font_size(font_size)
            .font_weight(500)
            .text_color(fg);
        if ok { base } else { base.opacity(0.45) }
    });
    pressable(node, AriaRole::Button, a11y_label, run).child(Text(label))
}

fn action_button<P: Fn() -> DevToolsPalette + Copy + 'static>(
    test_id: &'static str,
    label: &'static str,
    a11y_label: &'static str,
    destructive: bool,
    enabled: impl Fn() -> bool + Clone + 'static,
    pal: P,
    on_press: impl Fn() + Clone + 'static,
) -> impl View {
    guarded_chip(
        test_id,
        label,
        a11y_label,
        destructive,
        (6.0, 2.0, 4.0, 10.5),
        enabled,
        pal,
        on_press,
    )
}

/// Renders the structural tree action strip, non-blocking `"Verifying…"` pill, and dismissible
/// rollback explanation banner when connected to `nv dev`.
pub(crate) fn tree_action_strip_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let s_has = state.clone();
    Show::new(
        move || s_has.has_source(),
        move || {
            let s_ins_en = state.clone();
            let s_ins_go = state.clone();
            let s_up_en = state.clone();
            let s_up_go = state.clone();
            let s_dn_en = state.clone();
            let s_dn_go = state.clone();
            let s_wrap_en = state.clone();
            let s_wrap_go = state.clone();
            let s_unwrap_en = state.clone();
            let s_unwrap_go = state.clone();
            let s_ext_en = state.clone();
            let s_ext_go = state.clone();
            let s_del_en = state.clone();
            let s_del_go = state.clone();
            let s_verifying = state.clone();
            let s_banner_show = state.clone();
            let s_banner_txt = state.clone();
            let s_banner_dismiss = state.clone();

            Node::new()
                .style(TypedStyle::new().flex_col().flex_shrink(0.0))
                .child(
                    Node::new()
                        .test_id("nv-dt-structure-bar")
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .flex_shrink(0.0)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(4.0)
                                .padding_xy(8.0, 4.0)
                                .bg(p.bg_subtle)
                                .border_bottom_width(1.0)
                                .border_bottom_color(p.border)
                        })
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .align_items(FlexAlign::Center)
                                        .gap(4.0),
                                )
                                .child(action_button(
                                    "nv-dt-act-insert",
                                    "+ Insert",
                                    "Insert element",
                                    false,
                                    move || s_ins_en.can_edit_selected_structure(),
                                    pal,
                                    move || {
                                        s_ins_go.open_insert_picker(SourcePlacement::InsideLast)
                                    },
                                ))
                                .child(action_button(
                                    "nv-dt-act-move-up",
                                    "\u{2191}",
                                    "Move element up",
                                    false,
                                    move || s_up_en.can_move_selected_sibling(-1),
                                    pal,
                                    move || s_up_go.move_selected_sibling(-1),
                                ))
                                .child(action_button(
                                    "nv-dt-act-move-down",
                                    "\u{2193}",
                                    "Move element down",
                                    false,
                                    move || s_dn_en.can_move_selected_sibling(1),
                                    pal,
                                    move || s_dn_go.move_selected_sibling(1),
                                ))
                                .child(action_button(
                                    "nv-dt-act-wrap",
                                    "Wrap",
                                    "Wrap element in Node",
                                    false,
                                    move || s_wrap_en.can_edit_selected_structure(),
                                    pal,
                                    move || s_wrap_go.wrap_selected_element(),
                                ))
                                .child(action_button(
                                    "nv-dt-act-unwrap",
                                    "Unwrap",
                                    "Unwrap container element",
                                    false,
                                    move || s_unwrap_en.can_unwrap_selected(),
                                    pal,
                                    move || s_unwrap_go.unwrap_selected_element(false),
                                ))
                                .child(action_button(
                                    "nv-dt-act-extract",
                                    "Extract",
                                    "Extract component",
                                    false,
                                    move || s_ext_en.can_edit_selected_structure(),
                                    pal,
                                    move || s_ext_go.open_extract_form(),
                                ))
                                .child(action_button(
                                    "nv-dt-act-delete",
                                    "Delete",
                                    "Delete selected element",
                                    true,
                                    move || s_del_en.can_edit_selected_structure(),
                                    pal,
                                    move || s_del_go.remove_selected_element(),
                                )),
                        )
                        .child(Show::new(
                            move || s_verifying.is_verifying(),
                            move || {
                                Node::new()
                                    .test_id("nv-dt-verifying-pill")
                                    .style(move || {
                                        let p = pal();
                                        TypedStyle::new()
                                            .padding_xy(6.0, 2.0)
                                            .border_radius(4.0)
                                            .border_width(1.0)
                                            .border_color(p.border)
                                            .bg(p.bg_elevated)
                                            .font_size(10.0)
                                            .font_weight(500)
                                            .text_color(p.text_muted)
                                    })
                                    .child(Text("Verifying\u{2026}"))
                            },
                        )),
                )
                .child(Show::new(
                    move || s_banner_show.rollback_banner().is_some(),
                    move || {
                        let s_txt = s_banner_txt.clone();
                        let s_dis = s_banner_dismiss.clone();
                        let dismiss_btn =
                            Node::new()
                                .test_id("nv-dt-rollback-dismiss")
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .cursor(CursorKind::Pointer)
                                        .flex_shrink(0.0)
                                        .padding_xy(6.0, 2.0)
                                        .border_radius(4.0)
                                        .border_width(1.0)
                                        .border_color(p.error)
                                        .bg(p.bg)
                                        .font_size(10.0)
                                        .font_weight(600)
                                        .text_color(p.error)
                                });
                        Node::new()
                            .test_id("nv-dt-rollback-banner")
                            .style(move || {
                                let p = pal();
                                TypedStyle::new()
                                    .flex_row()
                                    .flex_shrink(0.0)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .gap(8.0)
                                    .padding_xy(8.0, 6.0)
                                    .bg(p.error_bg)
                                    .border_bottom_width(1.0)
                                    .border_bottom_color(p.error)
                            })
                            .child(
                                Node::new()
                                    .style(move || {
                                        TypedStyle::new()
                                            .flex_grow(1.0)
                                            .flex_shrink(1.0)
                                            .min_width_px(0.0)
                                            .font_size(10.5)
                                            .text_color(pal().error)
                                    })
                                    .child(Text(move || {
                                        s_txt.rollback_banner().unwrap_or_default()
                                    })),
                            )
                            .child(
                                pressable(
                                    dismiss_btn,
                                    AriaRole::Button,
                                    "Dismiss rollback banner",
                                    move || s_dis.dismiss_rollback_banner(),
                                )
                                .child(Text("Dismiss")),
                            )
                    },
                ))
        },
    )
}
