//! Computed layout, stacking-context summary, and semantic design-token inspector helpers.

pub(crate) mod pane;
pub mod tokens;

use nativeview_abi::FlexAlign;
use nativeview_engine::devtools::NodeDetailInfo;
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, OverflowWrap};
use nativeview_view::{IntoAnyView, Match, Node, Show, Text, View};

use crate::MONO_FONT;
use crate::palette::DevToolsPalette;
use crate::state::DevToolsState;

// Canonical `StackingReasonFlags` bit positions (verified against `nativeview_layout::StackingReasonFlags` in unit tests).
const STACKING_ROOT: u8 = 1 << 0;
const STACKING_Z_INDEX: u8 = 1 << 1;
const STACKING_OPACITY: u8 = 1 << 2;
const STACKING_TRANSFORM: u8 = 1 << 3;
const STACKING_ISOLATION: u8 = 1 << 4;
const STACKING_TOP_LAYER: u8 = 1 << 5;
const STACKING_FIXED: u8 = 1 << 6;
const STACKING_STICKY: u8 = 1 << 7;

/// Renders 1-click semantic design-token swatches for the active inline field editor.
pub(crate) fn token_presets_strip<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let s_ed = state.clone();
    Match::new(
        move || {
            let dark = s_ed.dark_mode.get();
            s_ed.editing.get().map(|e| (e.table, e.field, dark))
        },
        move |opt: &Option<(String, String, bool)>| {
            let Some((table, field, dark)) = opt.as_ref() else {
                return ().into_any_view();
            };
            let presets = tokens::presets_for_field(table, field, *dark);
            if presets.is_empty() {
                return ().into_any_view();
            }
            let mut row = Node::new()
                .test_id("nv-dt-token-presets")
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(4.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new().font_size(9.5).text_color(p.text_muted)
                        })
                        .child(Text("Tokens:")),
                );
            for preset in presets {
                let s_clk = state.clone();
                let t_clk = table.clone();
                let f_clk = field.clone();
                let val_clk = preset.value.clone();
                let swatch = preset.swatch;
                let mut chip = Node::new()
                    .test_id(format!("nv-dt-token-{}", preset.token))
                    .style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .cursor(CursorKind::Pointer)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(4.0)
                            .padding_xy(5.0, 2.0)
                            .border_radius(4.0)
                            .border_width(1.0)
                            .border_color(p.border)
                            .bg(p.bg_elevated)
                    })
                    .on_press(move |_| {
                        let _ = untrack(|| s_clk.apply_override(&t_clk, &f_clk, &val_clk));
                    });
                if let Some(c) = swatch {
                    chip = chip.child(Node::new().style(move || {
                        let p = pal();
                        TypedStyle::new()
                            .width_px(9.0)
                            .height_px(9.0)
                            .border_radius(2.0)
                            .border_width(1.0)
                            .border_color(p.border)
                            .bg(c)
                    }));
                }
                chip = chip.child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(9.5)
                                .text_color(p.text)
                        })
                        .child(Text(preset.token)),
                );
                row = row.child(chip);
            }
            row.into_any_view()
        },
    )
}

/// Decodes a canonical `StackingReasonFlags` bitmask (bits 0–7) into human-readable labels.
pub fn decode_stacking_reasons(bits: u8) -> Vec<&'static str> {
    const REASONS: [(u8, &str); 8] = [
        (STACKING_ROOT, "root"),
        (STACKING_Z_INDEX, "z-index"),
        (STACKING_OPACITY, "opacity<1"),
        (STACKING_TRANSFORM, "transform"),
        (STACKING_ISOLATION, "isolation"),
        (STACKING_TOP_LAYER, "top-layer"),
        (STACKING_FIXED, "fixed"),
        (STACKING_STICKY, "sticky"),
    ];
    REASONS
        .iter()
        .filter_map(|&(mask, name)| ((bits & mask) != 0).then_some(name))
        .collect()
}

/// Renders a dense computed layout & stacking summary card for the selected node.
pub(crate) fn computed_layout_card<P: Fn() -> DevToolsPalette + Copy + 'static>(
    detail: &NodeDetailInfo,
    pal: P,
) -> impl View + use<P> {
    let rect_str = detail
        .rect
        .map(|r| {
            format!(
                "({:.1}, {:.1})  {:.1} × {:.1} pt",
                r.x, r.y, r.width, r.height
            )
        })
        .unwrap_or_else(|| "unlaid-out".to_owned());
    let z_str = detail
        .z_index
        .map(|z| format!("z:{}", z.raw()))
        .unwrap_or_else(|| "z:auto".to_owned());
    let reasons = decode_stacking_reasons(detail.stacking_reasons);
    let reasons_str = if reasons.is_empty() {
        String::new()
    } else {
        reasons.join(" · ")
    };
    let children_str = format!(
        "{} children · parent #{}",
        detail.children.len(),
        detail.parent_id.raw()
    );
    let overrides_count = detail.overridden_fields.len();

    Node::new()
        .test_id("nv-dt-computed-summary")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding_xy(8.0, 6.0)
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
                        .gap(6.0),
                )
                .child(summary_pill("Layout", rect_str, pal))
                .child(summary_pill("Stack", z_str, pal))
                .child(summary_pill("Tree", children_str, pal))
                .child(Show::new(overrides_count > 0, move || {
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .padding_xy(5.0, 2.0)
                                .border_radius(4.0)
                                .bg(p.edited_bg)
                                .font_family(MONO_FONT)
                                .font_size(9.5)
                                .font_weight(700)
                                .text_color(p.edited)
                        })
                        .child(Text(format!("{overrides_count} override(s)")))
                })),
        )
        .child(Show::new(!reasons_str.is_empty(), move || {
            let r = reasons_str.clone();
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(9.5)
                        .text_color(p.component)
                })
                .child(Text(format!("stacking context: {r}")))
        }))
}

fn summary_pill<P: Fn() -> DevToolsPalette + Copy + 'static>(
    label: &'static str,
    val: String,
    pal: P,
) -> impl View + use<P> {
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .max_width_pct(100.0)
                .align_items(FlexAlign::Center)
                .gap(4.0)
                .padding_xy(5.0, 2.0)
                .border_radius(4.0)
                .bg(p.bg_elevated)
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_shrink(0.0)
                        .font_size(9.5)
                        .text_color(p.text_muted)
                })
                .child(Text(label)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .overflow_wrap(OverflowWrap::Anywhere)
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .font_weight(600)
                        .text_color(p.text)
                })
                .child(Text(val)),
        )
}

#[cfg(test)]
mod tests {
    use nativeview_layout::StackingReasonFlags;

    use super::*;

    #[test]
    fn stacking_reason_bits_match_canonical_layout_flags_exactly() {
        assert_eq!(STACKING_ROOT, StackingReasonFlags::ROOT.bits());
        assert_eq!(STACKING_Z_INDEX, StackingReasonFlags::Z_INDEX.bits());
        assert_eq!(STACKING_OPACITY, StackingReasonFlags::OPACITY.bits());
        assert_eq!(STACKING_TRANSFORM, StackingReasonFlags::TRANSFORM.bits());
        assert_eq!(STACKING_ISOLATION, StackingReasonFlags::ISOLATION.bits());
        assert_eq!(STACKING_TOP_LAYER, StackingReasonFlags::TOP_LAYER.bits());
        assert_eq!(STACKING_FIXED, StackingReasonFlags::FIXED.bits());
        assert_eq!(STACKING_STICKY, StackingReasonFlags::STICKY.bits());

        let mask = StackingReasonFlags::ISOLATION
            .with(StackingReasonFlags::TOP_LAYER)
            .with(StackingReasonFlags::FIXED)
            .with(StackingReasonFlags::STICKY)
            .bits();
        assert_eq!(
            decode_stacking_reasons(mask),
            vec!["isolation", "top-layer", "fixed", "sticky"]
        );
    }
}
