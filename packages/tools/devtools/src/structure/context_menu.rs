//! Viewport-clamped right-click context menu mounted on `nv-devtools-root`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent, key_names};
use nativeview_engine::devtools::SourcePlacement;
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, Overflow};
use nativeview_view::{Node, Show, Text, View};

use crate::MONO_FONT;
use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;

const MENU_WIDTH_PX: f32 = 204.0;
const MENU_HEIGHT_PX: f32 = 296.0;
const MENU_MARGIN_PX: f32 = 4.0;

#[cfg(target_os = "macos")]
const SHORTCUT_MOVE_UP: &str = "\u{2325}\u{2191}";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_MOVE_UP: &str = "Alt+\u{2191}";

#[cfg(target_os = "macos")]
const SHORTCUT_MOVE_DOWN: &str = "\u{2325}\u{2193}";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_MOVE_DOWN: &str = "Alt+\u{2193}";

#[cfg(target_os = "macos")]
const SHORTCUT_WRAP: &str = "\u{2318}G";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_WRAP: &str = "Ctrl+G";

#[cfg(target_os = "macos")]
const SHORTCUT_UNWRAP: &str = "\u{21e7}\u{2318}G";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_UNWRAP: &str = "Ctrl+Shift+G";

#[cfg(target_os = "macos")]
const SHORTCUT_EXTRACT: &str = "\u{2325}\u{2318}C";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_EXTRACT: &str = "Ctrl+Alt+C";

#[cfg(target_os = "macos")]
const SHORTCUT_DELETE: &str = "\u{232b}";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_DELETE: &str = "Del";

/// Clamps context menu anchor `(x, y)` so the menu rectangle stays inside `(viewport_w, viewport_h)`.
pub fn clamp_menu_position(
    x: f32,
    y: f32,
    viewport_w: f32,
    viewport_h: f32,
    menu_w: f32,
    menu_h: f32,
) -> (f32, f32) {
    let max_x = (viewport_w - menu_w - MENU_MARGIN_PX).max(MENU_MARGIN_PX);
    let max_y = (viewport_h - menu_h - MENU_MARGIN_PX).max(MENU_MARGIN_PX);
    (
        x.clamp(MENU_MARGIN_PX, max_x),
        y.clamp(MENU_MARGIN_PX, max_y),
    )
}

fn menu_divider<P: Fn() -> DevToolsPalette + Copy + 'static>(pal: P) -> impl View + use<P> {
    Node::new().style(move || {
        TypedStyle::new()
            .height_px(1.0)
            .margin_y(2.0)
            .bg(pal().border)
    })
}

fn menu_item<P: Fn() -> DevToolsPalette + Copy + 'static>(
    test_id: &'static str,
    label: &'static str,
    shortcut: &'static str,
    destructive: bool,
    enabled: impl Fn() -> bool + Clone + 'static,
    pal: P,
    on_press: impl Fn() + Clone + 'static,
) -> impl View {
    let en_run = enabled.clone();
    let en_txt = enabled.clone();
    let run = move || {
        if untrack(&en_run) {
            on_press();
        }
    };
    let row = Node::new().test_id(test_id).style(move || {
        let ok = enabled();
        let base = TypedStyle::new()
            .cursor(if ok {
                CursorKind::Pointer
            } else {
                CursorKind::Default
            })
            .flex_row()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::SpaceBetween)
            .gap(12.0)
            .padding_xy(8.0, 4.0)
            .border_radius(4.0)
            .bg(ColorRgba::TRANSPARENT);
        if ok { base } else { base.opacity(0.45) }
    });
    pressable(row, AriaRole::MenuItem, label, run)
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    let ok = en_txt();
                    TypedStyle::new().font_size(11.0).text_color(if !ok {
                        p.text_muted
                    } else if destructive {
                        p.error
                    } else {
                        p.text
                    })
                })
                .child(Text(label)),
        )
        .child(Show::new(!shortcut.is_empty(), move || {
            Node::new()
                .style(move || {
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(9.5)
                        .text_color(pal().text_muted)
                })
                .child(Text(shortcut))
        }))
}

/// Renders the floating Elements tree context menu on `nv-devtools-root` with full-panel backdrop.
pub(crate) fn tree_context_menu_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let s_open = state.clone();
    Show::new(
        move || s_open.source.structure.context_menu.with(Option::is_some),
        move || {
            let s_bg = state.clone();
            let s_pos = state.clone();
            let s_esc = state.clone();

            let s_edit = state.clone();
            let s_up_ok = state.clone();
            let s_dn_ok = state.clone();
            let s_unwrap_ok = state.clone();
            let s_usage_show = state.clone();
            let s_usage_ok = state.clone();
            let s_usage_go = state.clone();
            let s_jump_ok = state.clone();

            let s_ins_bf = state.clone();
            let s_ins_in = state.clone();
            let s_ins_af = state.clone();
            let s_up = state.clone();
            let s_dn = state.clone();
            let s_wrap = state.clone();
            let s_unwrap = state.clone();
            let s_ext = state.clone();
            let s_jump = state.clone();
            let s_del = state.clone();

            let can_edit_1 = s_edit.clone();
            let can_edit_2 = s_edit.clone();
            let can_edit_3 = s_edit.clone();
            let can_edit_4 = s_edit.clone();
            let can_edit_5 = s_edit.clone();
            let can_edit_6 = s_edit;

            Node::new()
                .test_id("nv-dt-tree-context-backdrop")
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_left_px(0.0)
                        .inset_right_px(0.0)
                        .inset_bottom_px(0.0)
                        .z_index(95)
                        .bg(ColorRgba::TRANSPARENT),
                )
                .on_press(move |_| s_bg.source.structure.context_menu.set(None))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if !cx.event().is_composing() && cx.event().key() == key_names::ESCAPE {
                        cx.prevent_default();
                        cx.stop_propagation();
                        s_esc.source.structure.context_menu.set(None);
                    }
                })
                .child(
                    Node::new()
                        .test_id("nv-dt-tree-context-menu")
                        .style(move || {
                            let p = pal();
                            let (vw, vh) = s_pos.source.structure.root_size.get();
                            let (ax, ay) = s_pos
                                .source
                                .structure
                                .context_menu
                                .with(|m| m.as_ref().map_or((8.0, 8.0), |c| (c.x, c.y)));
                            let max_h = (vh - 8.0).max(80.0);
                            let (left, top) = clamp_menu_position(
                                ax,
                                ay,
                                vw,
                                vh,
                                MENU_WIDTH_PX,
                                MENU_HEIGHT_PX.min(max_h),
                            );
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(left)
                                .inset_top_px(top)
                                .width_px(MENU_WIDTH_PX)
                                .max_height_px(max_h)
                                .overflow_x(Overflow::Hidden)
                                .overflow_y(Overflow::Auto)
                                .z_index(100)
                                .flex_col()
                                .gap(1.0)
                                .padding(4.0)
                                .border_radius(6.0)
                                .border_width(1.0)
                                .border_color(p.border)
                                .bg(p.bg_elevated)
                        })
                        .on_press(|cx| cx.stop_propagation())
                        .child(menu_item(
                            "nv-dt-ctx-insert-before",
                            "Insert Before\u{2026}",
                            "",
                            false,
                            move || can_edit_1.can_edit_selected_structure(),
                            pal,
                            move || s_ins_bf.open_insert_picker(SourcePlacement::Before),
                        ))
                        .child(menu_item(
                            "nv-dt-ctx-insert-inside",
                            "Insert Inside\u{2026}",
                            "I",
                            false,
                            move || can_edit_2.can_edit_selected_structure(),
                            pal,
                            move || s_ins_in.open_insert_picker(SourcePlacement::InsideLast),
                        ))
                        .child(menu_item(
                            "nv-dt-ctx-insert-after",
                            "Insert After\u{2026}",
                            "",
                            false,
                            move || can_edit_3.can_edit_selected_structure(),
                            pal,
                            move || s_ins_af.open_insert_picker(SourcePlacement::After),
                        ))
                        .child(menu_divider(pal))
                        .child(menu_item(
                            "nv-dt-ctx-move-up",
                            "Move Up",
                            SHORTCUT_MOVE_UP,
                            false,
                            move || s_up_ok.can_move_selected_sibling(-1),
                            pal,
                            move || {
                                s_up.source.structure.context_menu.set(None);
                                s_up.move_selected_sibling(-1);
                            },
                        ))
                        .child(menu_item(
                            "nv-dt-ctx-move-down",
                            "Move Down",
                            SHORTCUT_MOVE_DOWN,
                            false,
                            move || s_dn_ok.can_move_selected_sibling(1),
                            pal,
                            move || {
                                s_dn.source.structure.context_menu.set(None);
                                s_dn.move_selected_sibling(1);
                            },
                        ))
                        .child(menu_divider(pal))
                        .child(menu_item(
                            "nv-dt-ctx-wrap",
                            "Wrap in Node",
                            SHORTCUT_WRAP,
                            false,
                            move || can_edit_4.can_edit_selected_structure(),
                            pal,
                            move || {
                                s_wrap.source.structure.context_menu.set(None);
                                s_wrap.wrap_selected_element();
                            },
                        ))
                        .child(menu_item(
                            "nv-dt-ctx-unwrap",
                            "Unwrap",
                            SHORTCUT_UNWRAP,
                            false,
                            move || s_unwrap_ok.can_unwrap_selected(),
                            pal,
                            move || {
                                s_unwrap.source.structure.context_menu.set(None);
                                s_unwrap.unwrap_selected_element(false);
                            },
                        ))
                        .child(menu_item(
                            "nv-dt-ctx-extract",
                            "Extract Component\u{2026}",
                            SHORTCUT_EXTRACT,
                            false,
                            move || can_edit_5.can_edit_selected_structure(),
                            pal,
                            move || s_ext.open_extract_form(),
                        ))
                        .child(menu_divider(pal))
                        .child(Show::new(
                            move || {
                                s_usage_show.source.structure.context_menu.with(|m| {
                                    m.as_ref().is_some_and(|c| {
                                        c.used_place.is_some() && c.used_place != c.place
                                    })
                                })
                            },
                            move || {
                                let ok = s_usage_ok.clone();
                                let go = s_usage_go.clone();
                                menu_item(
                                    "nv-dt-ctx-jump-usage",
                                    "Jump to Usage",
                                    "",
                                    false,
                                    move || ok.has_source(),
                                    pal,
                                    move || {
                                        let place = untrack(|| {
                                            go.source.structure.context_menu.with(|m| {
                                                m.as_ref().and_then(|c| c.used_place.clone())
                                            })
                                        });
                                        go.source.structure.context_menu.set(None);
                                        if let Some(p) = place {
                                            go.open_source(&p);
                                        }
                                    },
                                )
                            },
                        ))
                        .child(menu_item(
                            "nv-dt-ctx-jump-source",
                            "Jump to Source",
                            "",
                            false,
                            move || {
                                s_jump_ok.has_source()
                                    && s_jump_ok.source.structure.context_menu.with(|m| {
                                        m.as_ref().and_then(|c| c.place.as_ref()).is_some()
                                    })
                            },
                            pal,
                            move || {
                                let place = untrack(|| {
                                    s_jump
                                        .source
                                        .structure
                                        .context_menu
                                        .with(|m| m.as_ref().and_then(|c| c.place.clone()))
                                });
                                s_jump.source.structure.context_menu.set(None);
                                if let Some(p) = place {
                                    s_jump.open_source(&p);
                                }
                            },
                        ))
                        .child(menu_item(
                            "nv-dt-ctx-delete",
                            "Delete",
                            SHORTCUT_DELETE,
                            true,
                            move || can_edit_6.can_edit_selected_structure(),
                            pal,
                            move || {
                                s_del.source.structure.context_menu.set(None);
                                s_del.remove_selected_element();
                            },
                        )),
                )
        },
    )
}
