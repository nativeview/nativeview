//! Texture, Font/Glyph Atlas, GPU Cache, and NodeStore hot-node memory diagnostics card.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::TreeSnapshot;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::{Node, Text, View};

use crate::MONO_FONT;
use crate::palette::DevToolsPalette;
use crate::perf::{AtlasMemoryStats, format_bytes};
use crate::state::DevToolsState;

/// Renders texture/font atlas memory bars (or an explicit unavailable notice when the host does
/// not publish `nv.perf`) plus hottest-mutating `NodeStore` nodes.
pub(crate) fn memory_section_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    atlas: Option<&AtlasMemoryStats>,
    tree: Option<&TreeSnapshot>,
) -> impl View + use<P> {
    let header_meta = match atlas {
        Some(a) => format!(
            "{} glyphs · {} typefaces · {} blobs · {} textures",
            a.glyph_count, a.typeface_count, a.paragraph_blobs, a.texture_count
        ),
        None => "Unavailable (no nv.perf plugin)".to_owned(),
    };

    let mut card = Node::new()
        .test_id("nv-dt-perf-memory")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(8.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_weight(700)
                                .text_color(p.text)
                        })
                        .child(Text("Texture & Font Atlas Memory")),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .text_color(p.text_muted)
                        })
                        .child(Text(header_meta)),
                ),
        );

    if let Some(a) = atlas {
        card = card
            .child(memory_meter_row(
                "nv-dt-mem-font-atlas",
                "Font / Glyph Atlas",
                a.font_atlas_used_bytes,
                a.font_atlas_budget_bytes,
                pal,
            ))
            .child(memory_meter_row(
                "nv-dt-mem-textures",
                "Texture & Image Cache",
                a.texture_used_bytes,
                a.texture_budget_bytes,
                pal,
            ))
            .child(memory_meter_row(
                "nv-dt-mem-gpu-cache",
                "GPU Resource Cache",
                a.gpu_cache_used_bytes,
                a.gpu_cache_budget_bytes,
                pal,
            ));
    } else {
        card = card.child(
            Node::new()
                .test_id("nv-dt-mem-unavailable")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .padding_xy(8.0, 6.0)
                        .border_radius(5.0)
                        .bg(p.bg_elevated)
                        .font_size(10.5)
                        .text_color(p.text_muted)
                })
                .child(Text(
                    "GPU / texture / font-atlas telemetry unavailable — host does not publish `nv.perf`.",
                )),
        );
    }

    if let Some(t) = tree {
        let mut hot: Vec<_> = t.nodes.iter().filter(|n| n.dirty_commits > 0).collect();
        hot.sort_by_key(|a| std::cmp::Reverse(a.dirty_commits));
        hot.truncate(6);

        let mut hot_box = Node::new()
            .test_id("nv-dt-hot-nodes")
            .style(TypedStyle::new().flex_col().gap(3.0))
            .child(
                Node::new()
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .font_size(10.5)
                            .font_weight(700)
                            .text_color(p.text_muted)
                    })
                    .child(Text(format!(
                        "NodeStore Footprint ({} live nodes · {} hot)",
                        t.total_live_nodes,
                        hot.len()
                    ))),
            );

        for n in hot {
            let nid = n.node_id.raw();
            let label = match &n.test_id {
                Some(tid) => format!("#{nid} <{}> #{tid}", n.primary_table),
                None => format!("#{nid} <{}>", n.primary_table),
            };
            let commits = format!("{} dirty commits", n.dirty_commits);
            let s = state.clone();
            hot_box = hot_box.child(
                Node::new()
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .cursor(CursorKind::Pointer)
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(6.0)
                            .padding_xy(6.0, 3.0)
                            .border_radius(4.0)
                            .bg(p.bg_elevated)
                    })
                    .on_press(move |_| s.jump_to_node(nid))
                    .child(
                        Node::new()
                            .style(move || {
                                let p = pal();
                                TypedStyle::new()
                                    .font_family(MONO_FONT)
                                    .font_size(10.0)
                                    .text_color(p.tag)
                            })
                            .child(Text(label)),
                    )
                    .child(
                        Node::new()
                            .style(move || {
                                let p = pal();
                                TypedStyle::new()
                                    .font_family(MONO_FONT)
                                    .font_size(10.0)
                                    .text_color(p.warn)
                            })
                            .child(Text(commits)),
                    ),
            );
        }
        card = card.child(hot_box);
    }

    card
}

fn memory_meter_row<P: Fn() -> DevToolsPalette + Copy + 'static>(
    test_id: &'static str,
    label: &'static str,
    used: u64,
    budget: u64,
    pal: P,
) -> impl View + use<P> {
    let denom = budget.max(1) as f64;
    let pct = ((used as f64 / denom) * 100.0).clamp(0.0, 100.0) as f32;
    let bar_pct = if used > 0 { pct.max(2.0) } else { 0.0 };
    let high = pct >= 80.0;
    let medium = pct >= 60.0 && !high;
    let readout = format!(
        "{} / {} ({:.0}%)",
        format_bytes(used),
        format_bytes(budget),
        pct
    );

    Node::new()
        .test_id(test_id)
        .style(TypedStyle::new().flex_col().gap(3.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_size(10.5)
                                .font_weight(600)
                                .text_color(p.text)
                        })
                        .child(Text(label)),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .text_color(if high {
                                    p.error
                                } else if medium {
                                    p.warn
                                } else {
                                    p.text_muted
                                })
                        })
                        .child(Text(readout)),
                ),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(6.0)
                        .border_radius(3.0)
                        .bg(p.bg)
                })
                .child(Node::new().style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .width_pct(bar_pct)
                        .height_px(6.0)
                        .border_radius(3.0)
                        .bg(if high {
                            p.error
                        } else if medium {
                            p.warn
                        } else {
                            p.accent
                        })
                })),
        )
}
