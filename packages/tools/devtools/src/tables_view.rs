//! Wire-table property cards and inline field controls (color swatches, bool toggles, small-enum
//! chips, and click-to-edit value pills) for the Styles Inspector pane.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_engine::devtools::{WireFieldSnapshot, WireTableSnapshot, WireValue};
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::{AnyView, IntoAnyView, Node, Show, Text, View};

use crate::inspector::tokens::match_field_token;
use crate::palette::DevToolsPalette;
use crate::source::link::place_link;
use crate::state::DevToolsState;
use crate::MONO_FONT;

/// Renders one `WireTableSnapshot` card (`nv.layout`, `nv.visual`, `nv.text`, etc.) with all of
/// its interactive field rows matching `filter_needle`. Returns `None` when filtered out.
pub(crate) fn table_card_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    table: WireTableSnapshot,
    overridden: &[(u64, String)],
    filter_needle: &str,
) -> Option<impl View + use<P>> {
    let dark = untrack(|| state.dark_mode.get());
    let table_matches = filter_needle.is_empty()
        || nativeview_abi::contains_ignore_ascii_case(&table.name, filter_needle);
    let fields: Vec<WireFieldSnapshot> = if table_matches {
        table.fields
    } else {
        table
            .fields
            .into_iter()
            .filter(|f| {
                nativeview_abi::contains_ignore_ascii_case(&f.name, filter_needle)
                    || nativeview_abi::contains_ignore_ascii_case(
                        &f.value.display_compact(),
                        filter_needle,
                    )
                    || match_field_token(&table.name, &f.name, &f.value, dark).is_some_and(|m| {
                        nativeview_abi::contains_ignore_ascii_case(m.token, filter_needle)
                    })
            })
            .collect()
    };
    if !filter_needle.is_empty() && fields.is_empty() {
        return None;
    }

    let tkey = table.key;
    let tname = table.name.clone();
    let header_label = if table.inherited {
        format!("{} (inherited)", table.name)
    } else {
        table.name.clone()
    };
    let listeners = if table.events.is_empty() {
        None
    } else {
        Some(format!("listeners: {}", table.events.join(", ")))
    };

    let mut card = Node::new()
        .test_id(format!("nv-dt-table-{}", table.name))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding(7.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(11.0)
                        .font_weight(700)
                        .text_color(p.text)
                })
                .child(Text(header_label)),
        )
        .child(Show::new(listeners.is_some(), move || {
            let l = listeners.clone().unwrap_or_default();
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(p.attr)
                })
                .child(Text(l))
        }));

    for field in fields {
        let is_overridden = overridden
            .iter()
            .any(|(k, f)| *k == tkey && f == &field.name);
        card = card.child(field_row_view(
            state.clone(),
            pal,
            tname.clone(),
            field,
            is_overridden,
            dark,
        ));
    }
    Some(card)
}

fn field_row_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    table_name: String,
    field: WireFieldSnapshot,
    is_overridden: bool,
    dark: bool,
) -> AnyView {
    let fname = field.name.clone();
    let val_display = field.value.display_compact();
    let matched_token = match_field_token(&table_name, &fname, &field.value, dark);
    let initial_edit = if matches!(field.value, WireValue::None) {
        String::new()
    } else {
        val_display.clone()
    };
    let color_swatch = match field.value {
        WireValue::Color(bits) => Some(ColorRgba::from_u32(bits)),
        _ => None,
    };
    let bool_val = match field.value {
        WireValue::Bool(b) => Some(b),
        _ => None,
    };
    let small_enum_variants =
        if !field.is_flags && !field.variants.is_empty() && field.variants.len() <= 8 {
            Some(field.variants.clone())
        } else {
            None
        };
    let active_enum_raw = match field.value {
        WireValue::Enum { raw, .. } => Some(raw),
        _ => None,
    };
    let name_display = if field.is_explicit {
        format!("{fname} *")
    } else {
        fname.clone()
    };

    let s_click = state.clone();
    let t_click = table_name.clone();
    let f_click = fname.clone();

    let mut name = Node::new().style(TypedStyle::new().flex_col().gap(1.0)).child(
        Node::new()
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .font_family(MONO_FONT)
                    .font_size(10.5)
                    .text_color(if is_overridden { p.edited } else { p.text_muted })
            })
            .child(Text(name_display)),
    );
    if let Some((place, others)) = field.places.split_first() {
        name = name.child(
            Node::new()
                .test_id(format!("nv-dt-place-{table_name}.{fname}"))
                .child(place_link(&state, pal, place, others.len())),
        );
    }

    let mut row = Node::new()
        .test_id(format!("nv-dt-field-{table_name}.{fname}"))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0)
                .padding_xy(5.0, 3.0)
                .border_radius(4.0)
                .bg(if is_overridden {
                    p.edited_bg
                } else {
                    ColorRgba::TRANSPARENT
                })
        })
        .child(name);

    if let Some(b) = bool_val {
        let s_b = state.clone();
        let t_b = table_name.clone();
        let f_b = fname.clone();
        row = row.child(
            Node::new()
                .test_id(format!("nv-dt-bool-{table_name}.{fname}"))
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(6.0, 2.0)
                        .border_radius(4.0)
                        .border_width(1.0)
                        .border_color(if b { p.accent } else { p.border })
                        .bg(if b { p.accent } else { p.bg_elevated })
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(if b { p.accent_fg } else { p.text })
                })
                .on_press(move |_| {
                    s_b.apply_override(&t_b, &f_b, if b { "false" } else { "true" });
                })
                .child(Text(if b { "true" } else { "false" })),
        );
    } else if let Some(variants) = small_enum_variants {
        let mut chips = Node::new().style(
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .gap(3.0),
        );
        for (vname, vraw) in variants {
            let is_cur = active_enum_raw == Some(vraw);
            let s_v = state.clone();
            let t_v = table_name.clone();
            let f_v = fname.clone();
            let vn_click = vname.clone();
            chips = chips.child(
                Node::new()
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .cursor(CursorKind::Pointer)
                            .padding_xy(5.0, 1.0)
                            .border_radius(3.0)
                            .border_width(1.0)
                            .border_color(if is_cur { p.accent } else { p.border })
                            .bg(if is_cur { p.accent } else { p.bg_elevated })
                            .font_family(MONO_FONT)
                            .font_size(10.0)
                            .text_color(if is_cur { p.accent_fg } else { p.text })
                    })
                    .on_press(move |_| {
                        s_v.apply_override(&t_v, &f_v, &vn_click);
                    })
                    .child(Text(vname)),
            );
        }
        row = row.child(chips);
    } else {
        let mut val_btn = Node::new()
            .test_id(format!("nv-dt-val-{table_name}.{fname}"))
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .cursor(CursorKind::Pointer)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(5.0)
                    .padding_xy(6.0, 2.0)
                    .border_radius(4.0)
                    .border_width(1.0)
                    .border_color(p.border)
                    .bg(p.bg_elevated)
            })
            .on_press(move |_| {
                s_click.begin_edit(t_click.clone(), f_click.clone(), initial_edit.clone());
            });
        if let Some(swatch) = color_swatch {
            val_btn = val_btn.child(Node::new().style(move || {
                let p = pal();
                TypedStyle::new()
                    .width_px(11.0)
                    .height_px(11.0)
                    .border_radius(2.0)
                    .border_width(1.0)
                    .border_color(p.border)
                    .bg(swatch)
            }));
        }
        if let Some(tok) = matched_token {
            val_btn = val_btn.child(
                Node::new()
                    .test_id(format!("nv-dt-tok-badge-{table_name}.{fname}"))
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .padding_xy(4.0, 1.0)
                            .border_radius(3.0)
                            .bg(p.component_bg)
                            .font_family(MONO_FONT)
                            .font_size(9.0)
                            .font_weight(600)
                            .text_color(p.component)
                    })
                    .child(Text(tok.token)),
            );
        }
        val_btn = val_btn.child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(p.text)
                })
                .child(Text(val_display)),
        );
        row = row.child(val_btn);
    }

    row.into_any_view()
}
