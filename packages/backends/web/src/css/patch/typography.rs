//! Patched `Typography` declarations, and the line clamp, which depends on more than one table.

use nativeview_abi::num::write_u64;
use nativeview_abi::ColorRgba;
use nativeview_store::{prop_written, NodeStore, ResourceId, RowPatchView};
use nativeview_tables::font_settings::{Axes, Features};
use nativeview_tables::tables::{
    resolve_inherited_font, resolve_inherited_text_overflow_ids, CalcTable, Display, Layout, Scroll,
    Scrollbars, TextContent, TextOverflow, TextWrap, Typography, VerticalAlign, Visual, WhiteSpace,
};

use super::{sink, Patched, PatchedTables, PatchNodeCtx};
use crate::css::class_tokens::inline_flags;
use crate::css::text::{
    write_font_family_css, write_font_settings_css, write_font_style_css, write_clamp_mark_css,
    write_line_height_css, write_lines_max_height, write_script_font_size_css, write_text_decoration_css,
    write_text_decoration_color_css, write_text_decoration_style_css,
    write_text_decoration_thickness_css, write_text_underline_offset_css,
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
    restored: &mut String,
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
    if let Some(color) = text.written(Typography::TEXT_DECORATION_COLOR) {
        write_text_decoration_color_css(color.map(ColorRgba::from), out);
    }
    if let Some(thickness) = text.written(Typography::TEXT_DECORATION_THICKNESS) {
        write_text_decoration_thickness_css(thickness, out);
    }
    if let Some(offset) = text.written(Typography::TEXT_UNDERLINE_OFFSET) {
        write_text_underline_offset_css(offset, out);
    }
    if let Some(transform) = text.written(Typography::TEXT_TRANSFORM) {
        write_text_transform_css(transform, out);
    }
    emit_line_clamp_decls(t, store, node, out, restored);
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
        if !has_size {
            let said = node.any_rule(store, |rule| rule.get_prop(Typography::FONT_SIZE).is_some());
            let out = sink(said, out, restored);
            if align.is_script() {
                write_script_font_size_css(out);
            } else if text.base_explicit(Typography::VERTICAL_ALIGN).is_some_and(VerticalAlign::is_script) {
                out.push_str("font-size:inherit;");
            }
        }
    }
}

/// The line clamp of a patch. It sets `display`, `overflow` and `max-height` besides its own
/// properties. Taking it away gives the node back its own, and a patch that changes one of them
/// beside the clamp of the node writes that one again.
pub(super) fn emit_line_clamp_decls(
    t: &PatchedTables<'_>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
    restored: &mut String,
) {
    let text = Patched::<Typography>::over(t.tw, t.tm, store, node.node_id);
    let layout = Patched::<Layout>::over(t.lw, t.lm, store, node.node_id);
    let visual = Patched::<Visual>::over(t.vw, t.vm, store, node.node_id);

    let lines = text.written(Typography::MAX_LINES);
    let mark = text.written(Typography::TEXT_OVERFLOW);
    let marked = mark.is_some() || t.text_overflow_token_id.is_some();
    let own_mark = || {
        let inherited =
            store.zip(node.node_id).map(|(s, id)| resolve_inherited_text_overflow_ids(s, id));
        inherited.unwrap_or((TextOverflow::Ellipsis, ResourceId::NONE))
    };
    let token_text = |id| store.map_or("", |s| s.text_res(id));
    let own_lines = text.base_explicit(Typography::MAX_LINES).flatten();
    let Some(max_lines) = lines.unwrap_or(own_lines) else {
        if lines.is_some() {
            emit_unclamped_decls(&layout, &visual, store, node, out, restored);
        }
        if marked {
            let (own_mode, own_token) = own_mark();
            let token = t.text_overflow_token_id.unwrap_or(own_token);
            write_text_overflow_css(mark.unwrap_or(own_mode), token_text(token), out);
        }
        return;
    };
    let own_space = text.base_explicit(Typography::WHITE_SPACE);
    let space = text.written(Typography::WHITE_SPACE).or(own_space);
    let (own_mode, own_token) = own_mark();
    let (mode, token) =
        (mark.unwrap_or(own_mode), token_text(t.text_overflow_token_id.unwrap_or(own_token)));
    let form = LineClamp::of(max_lines, space == Some(WhiteSpace::NoWrap), mode, token);
    let own_form = own_lines.map(|lines| {
        LineClamp::of(lines, own_space == Some(WhiteSpace::NoWrap), own_mode, token_text(own_token))
    });
    let shown = layout.written(Layout::DISPLAY).map(|display| display != Display::None);
    let height_written = layout.written(Layout::MAX_HEIGHT).is_some();
    if lines.is_none() && own_form == Some(form) {
        if shown == Some(true) {
            out.push_str(form.display());
        }
        if visual.written(Visual::OVERFLOW_X).is_some()
            || visual.written(Visual::OVERFLOW_Y).is_some()
            || (t.has_sc && prop_written(t.scm, Scroll::SCROLLBARS))
        {
            out.push_str("overflow:hidden;");
        }
        if height_written && form == LineClamp::Height {
            write_lines_max_height(max_lines, out);
        }
        if marked && form == LineClamp::OneLine {
            write_text_overflow_css(mode, token, out);
        }
        return;
    }
    // A rule that ends the clamp gives back `display`, `overflow` and `max-height`, below all rules
    // that say something about them. There it must meet what this clamp sets.
    let ends = node.any_rule(store, |rule| rule.get_prop(Typography::MAX_LINES) == Some(None));
    if shown.unwrap_or_else(|| layout.effective(Layout::DISPLAY) != Display::None) {
        let hides = |rule: RowPatchView<'_>| match rule.get_prop(Layout::DISPLAY) {
            Some(Display::None) => true,
            other => ends && other.is_some(),
        };
        let below = shown.is_none() && node.any_rule(store, hides);
        sink(below, out, restored).push_str(form.display());
    }
    let overflow_written =
        visual.written(Visual::OVERFLOW_X).is_some() || visual.written(Visual::OVERFLOW_Y).is_some();
    let below = ends && !overflow_written && node.any_rule(store, says_overflow);
    sink(below, out, restored).push_str("overflow:hidden;");
    if form == LineClamp::Height {
        let below = ends && !height_written && node.any_rule(store, says_max_height);
        write_lines_max_height(max_lines, sink(below, out, restored));
    }
    write_clamp_mark_css(max_lines, form, mode, token, out);
    // What the clamp of the node sets and this one does not.
    if own_form != Some(form) {
        match own_form {
            Some(LineClamp::Height) if !height_written => {
                write_own_max_height(&layout, store, node, out, restored);
            }
            Some(LineClamp::OneLine) => out.push_str("text-overflow:clip;"),
            _ => {}
        }
    }
}

fn says_overflow(rule: RowPatchView<'_>) -> bool {
    rule.get_prop(Visual::OVERFLOW_X).is_some()
        || rule.get_prop(Visual::OVERFLOW_Y).is_some()
        || rule.get_prop(Scroll::SCROLLBARS).is_some()
}

fn says_max_height(rule: RowPatchView<'_>) -> bool {
    rule.get_prop(Layout::MAX_HEIGHT).is_some()
}

/// What the node has without a line clamp.
fn emit_unclamped_decls(
    layout: &Patched<'_, Layout>,
    visual: &Patched<'_, Visual>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
    restored: &mut String,
) {
    out.push_str("-webkit-line-clamp:none;");
    if layout.written(Layout::DISPLAY).is_none()
        && let (Some(store), Some(id)) = (store, node.node_id)
    {
        let display = layout.effective(Layout::DISPLAY);
        let said = node.any_rule(Some(store), |rule| rule.get_prop(Layout::DISPLAY).is_some());
        write_decl(
            "display:",
            match (display, inline_flags(store, id)) {
                (Display::Flex, (true, _)) => "inline",
                (Display::Flex, (_, true)) => "block",
                (Display::Flex, _) if store.has::<TextContent>(id) => "block",
                _ => display.keyword(),
            },
            sink(said, out, restored),
        );
    }
    let scroll = store
        .zip(node.node_id)
        .filter(|_| nativeview_tables::usage::scroll_used())
        .and_then(|(s, id)| s.try_row::<Scroll>(id));
    let axes = [("overflow-x:", Visual::OVERFLOW_X), ("overflow-y:", Visual::OVERFLOW_Y)];
    let overflow = sink(node.any_rule(store, says_overflow), out, restored);
    if let Some(scroll) = scroll {
        crate::css::paint::write_scroll_overflow_css(
            scroll.axes(),
            scroll.scrollbars() == Scrollbars::Always,
            overflow,
        );
    } else {
        for (property, axis) in axes {
            if visual.written(axis).is_none() {
                write_decl(property, visual.effective(axis).keyword(), overflow);
            }
        }
    }
    if layout.written(Layout::MAX_HEIGHT).is_none() {
        write_own_max_height(layout, store, node, out, restored);
    }
}

fn write_own_max_height(
    layout: &Patched<'_, Layout>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
    restored: &mut String,
) {
    let out = sink(node.any_rule(store, says_max_height), out, restored);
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
