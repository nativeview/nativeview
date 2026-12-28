//! Upfront atomic pre-validation of [`LiveTemplate`] programs and element literal props before
//! any tree or region mutation occurs.

use nativeview_abi::ColorRgba;
use nativeview_store::Length;
use nativeview_style_live::{Expr, LiveTemplate, TemplateOp};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AnchorPlacement, AnchorSizeMatch, Display};
use smallvec::SmallVec;

use super::BuiltTemplate;
use super::registry::{
    expr_to_style_spec, expr_to_typed_style, lookup_dev_component, validate_style_expr,
};
use crate::node::{LeafNode, Node, TextView};

fn eval_opt_str(expr: &Expr) -> Result<Option<String>, String> {
    match expr {
        Expr::Const(p) if p == "Option::None" || p == "None" => Ok(None),
        Expr::Call(p, args) if (p == "Option::Some" || p == "Some") && args.len() == 1 => args[0]
            .value::<String>()
            .map(Some)
            .map_err(|e| e.to_string()),
        other => other.value::<String>().map(Some).map_err(|e| e.to_string()),
    }
}

macro_rules! apply_element_props_impl {
    ($fn_name:ident, $ty:ty, is_node: $is_node:tt) => {
        pub(super) fn $fn_name(
            mut el: $ty,
            style: Option<&Expr>,
            props: &[(String, Expr)],
        ) -> Result<$ty, String> {
            if let Some(style_expr) = style {
                el = el.class(expr_to_style_spec(style_expr)?);
            }
            for (name, expr) in props {
                el = match name.as_str() {
                    "anchor_fill" => {
                        el.anchor_fill(expr.value::<AnchorSizeMatch>().map_err(|e| e.to_string())?)
                    }
                    "anchor_flip" => {
                        el.anchor_flip(expr.value::<bool>().map_err(|e| e.to_string())?)
                    }
                    "anchor_name" => el.anchor_name(eval_opt_str(expr)?),
                    "anchor_offset" => {
                        el.anchor_offset(expr.value::<f32>().map_err(|e| e.to_string())?)
                    }
                    "anchor_placement" => el.anchor_placement(
                        expr.value::<AnchorPlacement>().map_err(|e| e.to_string())?,
                    ),
                    "anchor_scope" => {
                        el.anchor_scope(expr.value::<bool>().map_err(|e| e.to_string())?)
                    }
                    "anchor_shift" => {
                        el.anchor_shift(expr.value::<bool>().map_err(|e| e.to_string())?)
                    }
                    "anchor_target" => el.anchor_target(eval_opt_str(expr)?),
                    "aria_keyshortcuts" => el.aria_keyshortcuts(eval_opt_str(expr)?),
                    "bg" => el.bg(expr.value::<ColorRgba>().map_err(|e| e.to_string())?),
                    "border_color" => {
                        el.border_color(expr.value::<ColorRgba>().map_err(|e| e.to_string())?)
                    }
                    "border_radius" => {
                        el.border_radius(expr.value::<f32>().map_err(|e| e.to_string())?)
                    }
                    "border_width" => {
                        el.border_width(expr.value::<f32>().map_err(|e| e.to_string())?)
                    }
                    "color" => el.color(expr.value::<ColorRgba>().map_err(|e| e.to_string())?),
                    "debug_id" => el.debug_id(eval_opt_str(expr)?),
                    "display" => el.display(expr.value::<Display>().map_err(|e| e.to_string())?),
                    "font_size" => el.font_size(expr.value::<f32>().map_err(|e| e.to_string())?),
                    "height" => el.height(expr.value::<Length>().map_err(|e| e.to_string())?),
                    "inert" => el.inert(expr.value::<bool>().map_err(|e| e.to_string())?),
                    "opacity" => el.opacity(expr.value::<f32>().map_err(|e| e.to_string())?),
                    "outline_color" => {
                        el.outline_color(expr.value::<ColorRgba>().map_err(|e| e.to_string())?)
                    }
                    "outline_offset" => {
                        el.outline_offset(expr.value::<f32>().map_err(|e| e.to_string())?)
                    }
                    "outline_width" => {
                        el.outline_width(expr.value::<f32>().map_err(|e| e.to_string())?)
                    }
                    "show_on" => el.show_on(
                        expr.value::<Option<MediaQuery>>()
                            .map_err(|e| e.to_string())?,
                    ),
                    "slot" | "data_slot" => el.slot(eval_opt_str(expr)?),
                    "test_id" => el.test_id(eval_opt_str(expr)?),
                    "until_found" => {
                        el.until_found(expr.value::<bool>().map_err(|e| e.to_string())?)
                    }
                    "width" => el.width(expr.value::<Length>().map_err(|e| e.to_string())?),
                    "z_index" => {
                        el.z_index(expr.value::<Option<i32>>().map_err(|e| e.to_string())?)
                    }
                    "style" => el.style(expr_to_typed_style(expr)?),
                    "class" => el.class(expr_to_style_spec(expr)?),
                    "is_group" => apply_is_group!(el, expr, $is_node),
                    other => return Err(format!("unsupported live element prop `{other}`")),
                };
            }
            Ok(el)
        }
    };
}

macro_rules! apply_is_group {
    ($el:ident, $expr:ident, true) => {
        $el.is_group($expr.value::<bool>().map_err(|e| e.to_string())?)
    };
    ($el:ident, $expr:ident, false) => {
        return Err("`is_group` is only supported on container `Node`".to_owned())
    };
}

apply_element_props_impl!(apply_node_props, Node, is_node: true);
apply_element_props_impl!(apply_leaf_props, LeafNode, is_node: false);
apply_element_props_impl!(apply_text_props, TextView, is_node: false);

/// Validates a single named literal prop on a synthetic `Node`, `LeafNode`, or `Text`.
pub(super) fn validate_element_prop(name: &str, expr: &Expr) -> Result<(), String> {
    let check_opt_str = |e: &Expr| -> Result<(), String> {
        match e {
            Expr::Const(p) if p == "Option::None" || p == "None" => Ok(()),
            Expr::Call(p, args) if (p == "Option::Some" || p == "Some") && args.len() == 1 => args
                [0]
            .value::<String>()
            .map(drop)
            .map_err(|e| e.to_string()),
            other => other.value::<String>().map(drop).map_err(|e| e.to_string()),
        }
    };
    match name {
        "anchor_fill" => expr
            .value::<AnchorSizeMatch>()
            .map(drop)
            .map_err(|e| e.to_string()),
        "anchor_flip" | "anchor_scope" | "anchor_shift" | "inert" | "is_group" | "until_found" => {
            expr.value::<bool>().map(drop).map_err(|e| e.to_string())
        }
        "anchor_name" | "anchor_target" | "aria_keyshortcuts" | "debug_id" | "slot"
        | "data_slot" | "test_id" => check_opt_str(expr),
        "anchor_offset" | "border_radius" | "border_width" | "font_size" | "opacity"
        | "outline_offset" | "outline_width" => {
            expr.value::<f32>().map(drop).map_err(|e| e.to_string())
        }
        "anchor_placement" => expr
            .value::<AnchorPlacement>()
            .map(drop)
            .map_err(|e| e.to_string()),
        "bg" | "border_color" | "color" | "outline_color" => expr
            .value::<ColorRgba>()
            .map(drop)
            .map_err(|e| e.to_string()),
        "display" => expr.value::<Display>().map(drop).map_err(|e| e.to_string()),
        "height" | "width" => expr.value::<Length>().map(drop).map_err(|e| e.to_string()),
        "show_on" => expr
            .value::<Option<MediaQuery>>()
            .map(drop)
            .map_err(|e| e.to_string()),
        "z_index" => expr
            .value::<Option<i32>>()
            .map(drop)
            .map_err(|e| e.to_string()),
        "style" | "class" => validate_style_expr(expr),
        other => Err(format!("unsupported live element prop `{other}`")),
    }
}

/// Validates internal structure, style programs, element literal props, and registered
/// `NewComponent` names + prop types before mutating any state.
pub(super) fn validate_template_global(tpl: &LiveTemplate) -> Result<(), String> {
    tpl.check_structure().map_err(|e| e.to_string())?;
    for (idx, style) in tpl.styles.iter().enumerate() {
        validate_style_expr(style).map_err(|e| format!("template style[{idx}]: {e}"))?;
    }
    let mut comp_depth = 0usize;
    for (op_idx, op) in tpl.ops.iter().enumerate() {
        match op {
            TemplateOp::OpenNode {
                props_start,
                props_len,
                ..
            } => {
                let slice = prop_slice(tpl, *props_start, *props_len);
                for (name, expr) in slice {
                    validate_element_prop(name, expr)
                        .map_err(|e| format!("op[{op_idx}] Node.{name}: {e}"))?;
                }
            }
            TemplateOp::Leaf {
                props_start,
                props_len,
                ..
            }
            | TemplateOp::Text {
                props_start,
                props_len,
                ..
            } => {
                let slice = prop_slice(tpl, *props_start, *props_len);
                for (name, expr) in slice {
                    if name == "is_group" {
                        return Err(format!(
                            "op[{op_idx}]: `is_group` is only supported on container `Node`"
                        ));
                    }
                    validate_element_prop(name, expr)
                        .map_err(|e| format!("op[{op_idx}].{name}: {e}"))?;
                }
            }
            TemplateOp::NewComponent {
                name,
                props_start,
                props_len,
                has_children,
                ..
            } => {
                let entry = lookup_dev_component(name).map_err(|e| format!("op[{op_idx}]: {e}"))?;
                let slice = prop_slice(tpl, *props_start, *props_len);
                (entry.check)(slice, *has_children)
                    .map_err(|e| format!("op[{op_idx}] {name}: {e}"))?;
                if *has_children {
                    comp_depth += 1;
                }
            }
            TemplateOp::CloseComponent => {
                comp_depth = comp_depth.saturating_sub(1);
            }
            TemplateOp::Keep(_) | TemplateOp::Slot(_) | TemplateOp::OpenSlotNode(_) => {
                if comp_depth > 0 {
                    return Err(format!(
                        "op[{op_idx}]: compiled Keep/Slot/OpenSlotNode cannot be nested inside NewComponent children"
                    ));
                }
            }
            TemplateOp::CloseNode => {}
        }
    }
    Ok(())
}

/// Computes which compiled slot indices are `OpenSlotNode`s from a [`BuiltTemplate`].
pub(super) fn built_open_slot_mask(built: &BuiltTemplate) -> Vec<bool> {
    let mut mask = vec![false; usize::from(built.slot_count)];
    for &op in built.ops {
        if let super::BuiltOp::OpenSlotNode { slot_idx, .. } = op {
            mask[usize::from(slot_idx)] = true;
        }
    }
    mask
}

/// Validates `tpl` against site metadata `(built_hash, slot_count, static_count, open_slot_mask)`.
pub(super) fn validate_template_for_meta(
    tpl: &LiveTemplate,
    built_hash: u64,
    slot_count: u16,
    static_count: u16,
    open_slot_mask: &[bool],
) -> Result<(), String> {
    tpl.check_against_built(built_hash, slot_count, static_count)
        .map_err(|e| e.to_string())?;
    for (op_idx, op) in tpl.ops.iter().enumerate() {
        match *op {
            TemplateOp::OpenSlotNode(slot) => {
                if !open_slot_mask
                    .get(usize::from(slot))
                    .copied()
                    .unwrap_or(false)
                {
                    return Err(format!(
                        "op[{op_idx}]: OpenSlotNode({slot}) targets non-container compiled slot"
                    ));
                }
            }
            TemplateOp::Slot(slot) => {
                if open_slot_mask
                    .get(usize::from(slot))
                    .copied()
                    .unwrap_or(false)
                {
                    return Err(format!(
                        "op[{op_idx}]: Slot({slot}) targets compiled OpenSlotNode container slot"
                    ));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Validates `tpl` globally AND against a specific [`BuiltTemplate`].
pub(super) fn validate_template_for_built(
    tpl: &LiveTemplate,
    built: &BuiltTemplate,
) -> Result<(), String> {
    validate_template_global(tpl)?;
    let mask = built_open_slot_mask(built);
    validate_template_for_meta(
        tpl,
        built.built_hash,
        built.slot_count,
        built.static_count,
        &mask,
    )
}

/// Returns which compiled slots will be active under `tpl` (directly referenced OR inside a
/// `Keep(open_node)` subtree, pausing inheritance inside any explicitly referenced `OpenSlotNode`).
pub(super) fn collect_active_slots(tpl: &LiveTemplate, built: &BuiltTemplate) -> Vec<bool> {
    let slot_count = usize::from(built.slot_count);
    let static_count = usize::from(built.static_count);
    let mut active_slots = vec![false; slot_count];
    let mut explicit_keeps = vec![false; static_count];
    let mut explicit_open_slots = vec![false; slot_count];
    for op in &tpl.ops {
        match *op {
            TemplateOp::Slot(s) => {
                if usize::from(s) < slot_count {
                    active_slots[usize::from(s)] = true;
                }
            }
            TemplateOp::OpenSlotNode(s) => {
                if usize::from(s) < slot_count {
                    active_slots[usize::from(s)] = true;
                    explicit_open_slots[usize::from(s)] = true;
                }
            }
            TemplateOp::Keep(k) => {
                if usize::from(k) < static_count {
                    explicit_keeps[usize::from(k)] = true;
                }
            }
            _ => {}
        }
    }
    // Walk `built.ops`: each frame on `frame_inherit` records whether unmoved descendants of that
    // container are implicitly inherited (true under a kept static `OpenNode`, paused when an
    // explicitly referenced `OpenSlotNode` takes control of its own children in `tpl.ops`).
    let mut frame_inherit: SmallVec<[bool; 8]> = SmallVec::new();
    for &op in built.ops {
        let cur_inherit = frame_inherit.last().copied().unwrap_or(false);
        match op {
            super::BuiltOp::OpenNode { static_idx, .. } => {
                let inherit = explicit_keeps[usize::from(static_idx)] || cur_inherit;
                frame_inherit.push(inherit);
            }
            super::BuiltOp::OpenSlotNode { slot_idx, .. } => {
                let s = usize::from(slot_idx);
                if explicit_open_slots[s] {
                    active_slots[s] = true;
                    frame_inherit.push(false);
                } else if cur_inherit {
                    active_slots[s] = true;
                    frame_inherit.push(true);
                } else {
                    frame_inherit.push(false);
                }
            }
            super::BuiltOp::CloseNode => {
                let _ = frame_inherit.pop();
            }
            super::BuiltOp::Slot { slot_idx, .. } => {
                if cur_inherit {
                    active_slots[usize::from(slot_idx)] = true;
                }
            }
            super::BuiltOp::Leaf { .. } | super::BuiltOp::Text { .. } => {}
        }
    }
    active_slots
}

#[inline]
pub(super) fn prop_slice(tpl: &LiveTemplate, start: u16, len: u16) -> &[(String, Expr)] {
    let s = usize::from(start);
    let e = s + usize::from(len);
    &tpl.props[s..e]
}
