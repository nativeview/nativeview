//! Attribute synchronization and `NodeStore`-sourced plain-field geometry metric extraction for
//! [`crate::TextInputWebSystem`].

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    is_node_rtl, FontStyle, Interaction, Layout, TextAlign, Typography, Visual,
};
use nativeview_text_input::{
    effective_multiline, is_password_input, InputKind, InputMode, TextInputRef,
};
use nativeview_backend_web::WebSystemCommitCtx;

use crate::rect::PlainFieldMetrics;

pub(crate) fn sync_attr(ctx: &mut WebSystemCommitCtx<'_>, node: NodeId, name: &str, value: &str) {
    if value.is_empty() {
        ctx.remove_attr(node, name);
    } else {
        ctx.set_attr(node, name, value);
    }
}

pub(crate) fn sync_bool_attr(
    ctx: &mut WebSystemCommitCtx<'_>,
    node: NodeId,
    name: &str,
    present: bool,
) {
    if present {
        ctx.set_attr(node, name, "");
    } else {
        ctx.remove_attr(node, name);
    }
}

pub(crate) fn is_disabled(store: &NodeStore, node: NodeId) -> bool {
    store.try_row::<Interaction>(node).is_some_and(|i| i.disabled())
}

/// Attributes of `<input>` and `<textarea>`, removed from an element that is neither.
pub(crate) fn sync_control_attrs(
    ctx: &mut WebSystemCommitCtx<'_>,
    node: NodeId,
    ti: TextInputRef<'_>,
    rich: bool,
) {
    let im = match ti.input_mode() {
        InputMode::Text => "",
        mode => mode.whatwg_token(),
    };
    sync_attr(ctx, node, "inputmode", im);
    if rich {
        for name in [
            "type",
            "pattern",
            "placeholder",
            "autocomplete",
            "minlength",
            "maxlength",
            "required",
            "readonly",
        ] {
            ctx.remove_attr(node, name);
        }
        return;
    }
    if !effective_multiline(ti) {
        if is_password_input(ti) {
            ctx.set_attr(node, "type", "password");
        } else if ti.input_kind() == InputKind::Text {
            ctx.remove_attr(node, "type");
        } else {
            ctx.set_attr(node, "type", ti.input_kind().keyword());
        }
        sync_attr(ctx, node, "pattern", ti.pattern());
    } else {
        ctx.remove_attr(node, "type");
        ctx.remove_attr(node, "pattern");
    }
    sync_attr(ctx, node, "placeholder", ti.placeholder());
    sync_attr(
        ctx,
        node,
        "autocomplete",
        ti.autofill().map_or("", |a| a.whatwg_token()),
    );
    sync_bool_attr(ctx, node, "required", ti.required());
    sync_bool_attr(ctx, node, "readonly", ti.read_only());
    let min_str = ti.min_length().map(|ml| ml.to_string());
    sync_attr(ctx, node, "minlength", min_str.as_deref().unwrap_or(""));
    let ml_str = ti.max_length().map(|ml| ml.to_string());
    sync_attr(ctx, node, "maxlength", ml_str.as_deref().unwrap_or(""));
}

fn text_align_css(align: TextAlign) -> &'static str {
    match align {
        TextAlign::Left => "left",
        TextAlign::Center => "center",
        TextAlign::Right => "right",
        TextAlign::Justify => "justify",
        TextAlign::Start => "start",
        TextAlign::End => "end",
    }
}

fn font_style_css(style: FontStyle) -> &'static str {
    match style {
        FontStyle::Italic => "italic",
        FontStyle::Oblique => "oblique",
        FontStyle::Normal => "normal",
    }
}

/// Updates `dst` in place with typography, border, padding, direction, and masking metrics for
/// `node` directly from `NodeStore` (zero DOM readbacks, zero steady-state allocations). Returns
/// `true` when any metric changed.
pub(crate) fn update_plain_metrics(
    store: &NodeStore,
    node: NodeId,
    ti: TextInputRef<'_>,
    dst: &mut PlainFieldMetrics,
) -> bool {
    let (mut fs, mut fw, mut fsty, mut ls, mut ta, mut lh_len, mut ff) =
        (None, None, None, None, None, None, None);
    let mut cur = Some(node);
    for _ in 0..64 {
        let Some(nid) = cur else { break };
        if let Some(t) = store.try_row::<Typography>(nid) {
            if fs.is_none() && t.is_font_size_explicit() && t.font_size().is_finite() && t.font_size() > 0.0 {
                fs = Some(t.font_size());
            }
            if fw.is_none() && t.is_font_weight_explicit() && t.font_weight() > 0 {
                fw = Some(t.font_weight());
            }
            if fsty.is_none() && t.is_font_style_explicit() {
                fsty = Some(font_style_css(t.font_style()));
            }
            if ls.is_none() && t.is_letter_spacing_explicit() && t.letter_spacing().is_finite() {
                ls = Some(t.letter_spacing());
            }
            if ta.is_none() && t.is_text_align_explicit() {
                ta = Some(text_align_css(t.text_align()));
            }
            if lh_len.is_none() && t.is_line_height_explicit() {
                lh_len = Some(t.line_height());
            }
            if ff.is_none() && t.is_font_family_explicit() {
                let fam = store.text_res(t.font_family()).trim();
                if !fam.is_empty() {
                    ff = Some(fam);
                }
            }
            if fs.is_some() && fw.is_some() && fsty.is_some() && ls.is_some() && ta.is_some() && lh_len.is_some() && ff.is_some() {
                break;
            }
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    let font_size = fs.unwrap_or(14.0);
    let font_weight = fw.unwrap_or(400);
    let font_style = fsty.unwrap_or("normal");
    let letter_spacing = ls.unwrap_or(0.0);
    let text_align = ta.unwrap_or("start");
    let line_height_px = lh_len.map_or(font_size * 1.4, |lh| {
        if lh.is_points() && lh.value().is_finite() && lh.value() > 0.0 {
            lh.value()
        } else if lh.is_percent() && lh.value().is_finite() && lh.value() > 0.0 {
            font_size * (lh.value() / 100.0)
        } else {
            font_size * 1.4
        }
    });
    let px = |len: nativeview_store::Length| {
        if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
            len.value()
        } else {
            0.0
        }
    };
    let (pad_left, pad_top, pad_right, pad_bottom) = store
        .try_row::<Layout>(node)
        .map(|l| {
            (
                px(l.padding_left()),
                px(l.padding_top()),
                px(l.padding_right()),
                px(l.padding_bottom()),
            )
        })
        .unwrap_or((0.0, 0.0, 0.0, 0.0));
    let border_width = store
        .try_row::<Visual>(node)
        .map(|v| v.border_width())
        .filter(|w| w.is_finite() && *w > 0.0)
        .unwrap_or(0.0);
    let font_family = ff.unwrap_or("");
    let multiline = effective_multiline(ti);
    let secure = is_password_input(ti);
    let rtl = is_node_rtl(store, node);

    let mut changed = false;
    if dst.font_family.as_str() != font_family {
        dst.font_family.clear();
        dst.font_family.push_str(font_family);
        changed = true;
    }
    if dst.font_size != font_size
        || dst.font_weight != font_weight
        || dst.font_style != font_style
        || dst.line_height_px != line_height_px
        || dst.letter_spacing != letter_spacing
        || dst.text_align != text_align
        || dst.border_width != border_width
        || dst.multiline != multiline
        || dst.secure != secure
        || dst.rtl != rtl
        || dst.pad_left != pad_left
        || dst.pad_top != pad_top
        || dst.pad_right != pad_right
        || dst.pad_bottom != pad_bottom
    {
        dst.font_size = font_size;
        dst.font_weight = font_weight;
        dst.font_style = font_style;
        dst.line_height_px = line_height_px;
        dst.letter_spacing = letter_spacing;
        dst.text_align = text_align;
        dst.border_width = border_width;
        dst.multiline = multiline;
        dst.secure = secure;
        dst.rtl = rtl;
        dst.pad_left = pad_left;
        dst.pad_top = pad_top;
        dst.pad_right = pad_right;
        dst.pad_bottom = pad_bottom;
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, Length, NodeStore, TextRes};
    use nativeview_text_input::TextInput;

    #[test]
    fn update_plain_metrics_inherits_ancestor_typography() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let grandparent = tx.create();
        let parent_unset_family = tx.create();
        let child_unset_family = tx.create();
        let parent_blank_family = tx.create();
        let child_blank_family = tx.create();
        let inter = TextRes::from("Inter");
        let blank = TextRes::from("   ");
        tx.edit::<Typography>(grandparent).font_family(Some(&inter));
        for p in [parent_unset_family, parent_blank_family] {
            tx.edit::<Typography>(p)
                .font_size(22.0)
                .font_weight(700)
                .font_style(FontStyle::Italic)
                .letter_spacing(1.5)
                .text_align(TextAlign::Right)
                .line_height(Length::points(30.0));
        }
        tx.edit::<Typography>(parent_blank_family).font_family(Some(&blank));
        tx.edit::<TextInput>(child_unset_family).value("hello");
        tx.edit::<TextInput>(child_blank_family).value("world");
        tx.set_children(NodeId::ROOT, &[grandparent]);
        tx.set_children(grandparent, &[parent_unset_family, parent_blank_family]);
        tx.set_children(parent_unset_family, &[child_unset_family]);
        tx.set_children(parent_blank_family, &[child_blank_family]);
        tx.commit_into(&mut changes);

        for child in [child_unset_family, child_blank_family] {
            let ti = store.try_row::<TextInput>(child).expect("child text input");
            let mut metrics = PlainFieldMetrics::default();
            assert!(update_plain_metrics(&store, child, ti, &mut metrics));
            assert_eq!(metrics.font_size, 22.0);
            assert_eq!(metrics.font_weight, 700);
            assert_eq!(metrics.font_style, "italic");
            assert_eq!(metrics.letter_spacing, 1.5);
            assert_eq!(metrics.text_align, "right");
            assert_eq!(metrics.line_height_px, 30.0);
            assert_eq!(metrics.font_family, "Inter");
            assert!(!update_plain_metrics(&store, child, ti, &mut metrics));
        }
    }
}
