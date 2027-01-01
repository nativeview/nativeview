//! Patched `Typography` declarations, and the line clamp, which depends on more than one table.

use nativeview_abi::num::write_u64;
use nativeview_abi::ColorRgba;
use nativeview_store::{prop_written, NodeStore, ResourceId};
use nativeview_tables::font_settings::{Axes, Features};
use nativeview_tables::tables::{
    resolve_inherited_font, resolve_inherited_text_overflow_ids, CalcTable, Display, Layout, Scroll,
    Scrollbars, TextContent, TextOverflow, TextWrap, Typography, VerticalAlign, Visual, WhiteSpace,
};

use super::{Patched, PatchedTables, PatchNodeCtx};
use crate::css::class_tokens::inline_flags;
use crate::css::text::{
    write_font_family_css, write_font_settings_css, write_font_style_css, write_line_clamp_css,
    write_line_height_css, write_text_decoration_css, write_text_decoration_style_css,
    write_text_overflow_css, write_text_transform_css, write_text_wrap_css, write_user_select_css,
    write_vertical_align_css, LineClamp,
};
use crate::css::tokens::write_semantic_color_var;
use crate::css::{
    canonical_f32, write_compact_length_with_calc, write_decl, write_px, CalcTables, Keyword, WriteCss,
};

pub(super) fn emit_typography_decls(
    t: &PatchedTables<'_>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
) {
    let text = Patched::<Typography>::over(t.tw, t.tm, store, node.node_id);
    if let Some(slot) = t.text_sem {
        out.push_str("color:");
        let _ = write_semantic_color_var(slot, out);
        out.push(';');
    } else if let Some(color) = text.written(Typography::COLOR) {
        out.push_str("color:");
        ColorRgba::from(color).write_css(out);
        out.push(';');
    }
    if let Some(size) = text.written(Typography::FONT_SIZE) {
        out.push_str("font-size:");
        write_px(canonical_f32(size), out);
        out.push(';');
    }
    if let Some(height) = text.written(Typography::LINE_HEIGHT) {
        write_line_height_css(height, out);
    }
    if let Some(id) = t.font_family_id {
        write_font_family_css(store.map_or("", |s| s.text_res(id)), out);
    }
    if let Some(align) = text.written(Typography::TEXT_ALIGN) {
        write_decl("text-align:", align.keyword(), out);
    }
    if let Some(weight) = text.written(Typography::FONT_WEIGHT) {
        out.push_str("font-weight:");
        write_u64(out, u64::from(weight.clamp(1, 1000)));
        out.push(';');
    }
    if let Some(style) = text.written(Typography::FONT_STYLE) {
        write_font_style_css(style, out);
    }
    if let Some(spacing) = text.written(Typography::LETTER_SPACING) {
        out.push_str("letter-spacing:");
        write_px(canonical_f32(spacing), out);
        out.push(';');
    }
    if let Some(wrap) = text.written(Typography::OVERFLOW_WRAP) {
        write_decl("overflow-wrap:", wrap.keyword(), out);
    }
    if let Some(mode) = text.written(Typography::WORD_BREAK) {
        write_decl("word-break:", mode.keyword(), out);
    }
    let white_space = text.written(Typography::WHITE_SPACE);
    if let Some(mode) = white_space {
        write_decl("white-space:", mode.keyword(), out);
    }
    // `white-space` also sets what `text-wrap` sets, so the wrapping of the node comes again.
    if let Some(wrap) = text.written(Typography::TEXT_WRAP).or_else(|| {
        white_space.and_then(|_| text.base_explicit(Typography::TEXT_WRAP)).filter(|&w| w != TextWrap::Wrap)
    }) {
        write_text_wrap_css(wrap, out);
    }
    if let Some(line) = text.written(Typography::TEXT_DECORATION) {
        write_text_decoration_css(line, out);
    }
    if let Some(style) = text.written(Typography::TEXT_DECORATION_STYLE) {
        write_text_decoration_style_css(style, out);
    }
    if let Some(transform) = text.written(Typography::TEXT_TRANSFORM) {
        write_text_transform_css(transform, out);
    }
    emit_line_clamp_decls(t, store, node, out);
    if let Some(mode) = text.written(Typography::USER_SELECT) {
        write_user_select_css(mode, out);
    }
    if nativeview_tables::usage::list_style_used() {
        crate::css::list::write_patch_list_css(t.tw, t.tm, t.list_marker_id, store, out);
    }
    if nativeview_tables::usage::font_settings_used() {
        if let Some(id) = t.font_variations_id {
            write_font_settings_css::<Axes>("font-variation-settings", id, store, out);
        }
        if let Some(id) = t.font_features_id {
            write_font_settings_css::<Features>("font-feature-settings", id, store, out);
        }
    }
    if let Some(align) = text.written(Typography::VERTICAL_ALIGN) {
        let has_size = text.written(Typography::FONT_SIZE).is_some()
            || text.base_explicit(Typography::FONT_SIZE).is_some();
        let parent_size = store
            .zip(node.node_id)
            .and_then(|(s, id)| Some((s, s.parent(id).filter(|&p| p != id)?)))
            .map(|(s, parent)| resolve_inherited_font(s, parent, 16.0, 400).0);
        write_vertical_align_css(align, has_size, parent_size, out);
        if !has_size
            && !align.is_script()
            && text.base_explicit(Typography::VERTICAL_ALIGN).is_some_and(VerticalAlign::is_script)
        {
            out.push_str("font-size:inherit;");
        }
    }
}

/// The line clamp of a patch. It sets `display`, `overflow` and `max-height` besides its own
/// properties, so it is written again when the patch changes one of those, and taking it away
/// gives the node back its own.
pub(super) fn emit_line_clamp_decls(
    t: &PatchedTables<'_>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
) {
    let text = Patched::<Typography>::over(t.tw, t.tm, store, node.node_id);
    let layout = Patched::<Layout>::over(t.lw, t.lm, store, node.node_id);
    let visual = Patched::<Visual>::over(t.vw, t.vm, store, node.node_id);

    let lines = text.written(Typography::MAX_LINES);
    let mark = text.written(Typography::TEXT_OVERFLOW);
    let marked = mark.is_some() || t.text_overflow_token_id.is_some();
    let resolve_mark = || {
        let inherited =
            store.zip(node.node_id).map(|(s, id)| resolve_inherited_text_overflow_ids(s, id));
        let (base_mode, base_token) = inherited.unwrap_or((TextOverflow::Ellipsis, ResourceId::NONE));
        let token = t.text_overflow_token_id.unwrap_or(base_token);
        (mark.unwrap_or(base_mode), store.map_or("", |s| s.text_res(token)))
    };
    let Some(max_lines) = lines.unwrap_or_else(|| text.base_explicit(Typography::MAX_LINES).flatten()) else {
        if lines.is_some() {
            emit_unclamped_decls(&layout, &visual, store, node, out);
        }
        if marked {
            let (mode, token) = resolve_mark();
            write_text_overflow_css(mode, token, out);
        }
        return;
    };
    let touched = lines.is_some()
        || marked
        || text.written(Typography::WHITE_SPACE).is_some()
        || (t.has_sc && prop_written(t.scm, Scroll::SCROLLBARS))
        || layout.written(Layout::DISPLAY).is_some()
        || layout.written(Layout::MAX_HEIGHT).is_some()
        || visual.written(Visual::OVERFLOW_X).is_some()
        || visual.written(Visual::OVERFLOW_Y).is_some();
    if !touched {
        return;
    }
    let base_space = text.base_explicit(Typography::WHITE_SPACE);
    let nowrap = text.written(Typography::WHITE_SPACE).or(base_space) == Some(WhiteSpace::NoWrap);
    let (mode, token) = resolve_mark();
    let hidden = layout.effective(Layout::DISPLAY) == Display::None;
    write_line_clamp_css(max_lines, nowrap, hidden, mode, token, out);
    // What the node's own clamp set and this one does not.
    let (Some(store), Some(id)) = (store, node.node_id) else { return };
    let Some(base_lines) = text.base_explicit(Typography::MAX_LINES).flatten() else { return };
    let (base_mode, base_token) = resolve_inherited_text_overflow_ids(store, id);
    let no_token = store.text_res(base_token).is_empty();
    let form = LineClamp::of(max_lines, nowrap, mode, token.is_empty());
    let base_form = LineClamp::of(base_lines, base_space == Some(WhiteSpace::NoWrap), base_mode, no_token);
    if form == base_form {
        return;
    }
    match base_form {
        LineClamp::Height if layout.written(Layout::MAX_HEIGHT).is_none() => {
            write_own_max_height(&layout, Some(store), out);
        }
        LineClamp::OneLine => out.push_str("text-overflow:clip;"),
        LineClamp::Height | LineClamp::Ellipsis => {}
    }
}

/// What the node has without a line clamp.
fn emit_unclamped_decls(
    layout: &Patched<'_, Layout>,
    visual: &Patched<'_, Visual>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
) {
    out.push_str("-webkit-line-clamp:none;");
    if layout.written(Layout::DISPLAY).is_none()
        && let (Some(store), Some(id)) = (store, node.node_id)
    {
        let display = layout.effective(Layout::DISPLAY);
        write_decl(
            "display:",
            match (display, inline_flags(store, id)) {
                (Display::Flex, (true, _)) => "inline",
                (Display::Flex, (_, true)) => "block",
                (Display::Flex, _) if store.has::<TextContent>(id) => "block",
                _ => display.keyword(),
            },
            out,
        );
    }
    let scroll = store
        .zip(node.node_id)
        .filter(|_| nativeview_tables::usage::scroll_used())
        .and_then(|(s, id)| s.try_row::<Scroll>(id));
    if let Some(scroll) = scroll {
        crate::css::paint::write_scroll_overflow_css(scroll.axes(), scroll.scrollbars() == Scrollbars::Always, out);
    } else {
        for (property, axis) in [("overflow-x:", Visual::OVERFLOW_X), ("overflow-y:", Visual::OVERFLOW_Y)] {
            if visual.written(axis).is_none() {
                write_decl(property, visual.effective(axis).keyword(), out);
            }
        }
    }
    if layout.written(Layout::MAX_HEIGHT).is_none() {
        write_own_max_height(layout, store, out);
    }
}

fn write_own_max_height(layout: &Patched<'_, Layout>, store: Option<&NodeStore>, out: &mut String) {
    let height = layout.effective(Layout::MAX_HEIGHT);
    out.push_str("max-height:");
    if height.is_auto() {
        out.push_str("none");
    } else {
        let calc = store
            .filter(|_| nativeview_tables::usage::calc_exprs_used())
            .zip(layout.base_res(Layout::CALC_EXPRS))
            .and_then(|(s, id)| s.resource::<CalcTable>(id));
        write_compact_length_with_calc(height, CalcTables::single(calc), out);
    }
    out.push(';');
}
