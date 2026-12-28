//! Layout Warnings diagnostics pane (`ZERO_SIZE`, `OVERFLOW_CLIP`, `OFFSCREEN`).

use nativeview_abi::FlexAlign;
use nativeview_engine::devtools::WarningEntry;
use nativeview_reactive::{ReadSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, Overflow};
use nativeview_view::{For, Node, Show, Text, View};

use crate::MONO_FONT;
use crate::palette::DevToolsPalette;
use crate::state::{DevToolsState, DevToolsTab};

fn format_warning_flags(bits: u8) -> String {
    let mut parts = Vec::new();
    if bits & (1 << 0) != 0 {
        parts.push("ZERO_SIZE");
    }
    if bits & (1 << 1) != 0 {
        parts.push("OVERFLOW_CLIP");
    }
    if bits & (1 << 2) != 0 {
        parts.push("OFFSCREEN");
    }
    parts.join(" | ")
}

/// Renders the clickable layout warnings list.
pub(crate) fn warnings_pane_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_empty = state.clone();
    let s_list = state.clone();
    let s_row = state.clone();

    Node::new()
        .test_id("nv-devtools-warnings-pane")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .overflow_y(Overflow::Auto)
                .padding(8.0)
                .gap(6.0)
                .bg(p.bg)
        })
        .child(Show::new(
            move || s_empty.warnings.get().is_empty(),
            move || {
                Node::new()
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .padding(14.0)
                            .border_radius(6.0)
                            .bg(p.bg_subtle)
                            .text_color(p.text_muted)
                            .font_size(12.0)
                    })
                    .child(Text("No layout warnings detected on live nodes."))
            },
        ))
        .child(For::new(
            move || s_list.warnings.get(),
            |w: &WarningEntry| (w.node_id, w.warnings),
            move |entry_sig: ReadSignal<WarningEntry>| {
                let entry = untrack(|| entry_sig.get());
                let nid = entry.node_id.raw();
                let s_click = s_row.clone();
                let header = format!("#{nid} <{}>", entry.primary_table);
                let flags = format_warning_flags(entry.warnings);
                let meta = match (&entry.component, &entry.test_id, entry.rect) {
                    (Some(c), Some(t), Some(r)) => {
                        format!(
                            "[{c}] #{t}  ({:.0}, {:.0} {:.0}×{:.0})",
                            r.x, r.y, r.width, r.height
                        )
                    }
                    (Some(c), None, Some(r)) => {
                        format!(
                            "[{c}]  ({:.0}, {:.0} {:.0}×{:.0})",
                            r.x, r.y, r.width, r.height
                        )
                    }
                    (None, Some(t), Some(r)) => {
                        format!(
                            "#{t}  ({:.0}, {:.0} {:.0}×{:.0})",
                            r.x, r.y, r.width, r.height
                        )
                    }
                    (_, _, Some(r)) => {
                        format!("({:.0}, {:.0} {:.0}×{:.0})", r.x, r.y, r.width, r.height)
                    }
                    _ => String::new(),
                };
                let place = entry
                    .place
                    .as_ref()
                    .map(|p| p.to_string())
                    .unwrap_or_default();

                Node::new()
                    .test_id(format!("nv-dt-warn-{nid}"))
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .cursor(CursorKind::Pointer)
                            .flex_col()
                            .gap(3.0)
                            .padding(8.0)
                            .border_radius(6.0)
                            .border_width(1.0)
                            .border_color(p.warn)
                            .bg(p.warn_bg)
                    })
                    .on_press(move |_| {
                        s_click.active_tab.set(DevToolsTab::Elements);
                        s_click.select_node(nid);
                    })
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(6.0),
                            )
                            .child(
                                Node::new()
                                    .style(move || {
                                        let p = pal();
                                        TypedStyle::new()
                                            .font_family(MONO_FONT)
                                            .font_size(11.0)
                                            .font_weight(600)
                                            .text_color(p.text)
                                    })
                                    .child(Text(header)),
                            )
                            .child(
                                Node::new()
                                    .style(move || {
                                        let p = pal();
                                        TypedStyle::new()
                                            .font_family(MONO_FONT)
                                            .font_size(10.0)
                                            .font_weight(700)
                                            .text_color(p.warn)
                                    })
                                    .child(Text(flags)),
                            ),
                    )
                    .child(Show::new(!meta.is_empty(), move || {
                        let m = meta.clone();
                        Node::new()
                            .style(move || {
                                let p = pal();
                                TypedStyle::new()
                                    .font_family(MONO_FONT)
                                    .font_size(10.5)
                                    .text_color(p.text_muted)
                            })
                            .child(Text(m))
                    }))
                    .child(Show::new(!place.is_empty(), move || {
                        let s = place.clone();
                        Node::new()
                            .style(move || {
                                let p = pal();
                                TypedStyle::new()
                                    .font_family(MONO_FONT)
                                    .font_size(10.0)
                                    .text_color(p.accent)
                            })
                            .child(Text(s))
                    }))
            },
        ))
}
