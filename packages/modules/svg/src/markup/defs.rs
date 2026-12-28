//! `<clipPath>` (`userSpaceOnUse`) and `<filter>` (`<feGaussianBlur>`, `<feDropShadow>`) resolution.

use roxmltree::Node;

use super::geometry::{build_geometry_path, cmd_coords, transform_path};
use super::values::{color, invalid, length, number_list, opacity, transform};
use super::{is_svg, Builder, SvgMarkupError, SVG_NS, XLINK_NS};
use crate::desc::MAX_SVG_FILTER_SIGMA;
use crate::gradient::{Affine2D, DropShadow, LayerEffect};
use crate::path_parser::coord_valid;
use crate::shape::{FillRule, VectorPathCmd};
use crate::{ColorRgba, MAX_SVG_CMDS};

/// Result of resolving a referenced `<clipPath>` element.
pub(super) enum ResolvedClip {
    /// Non-empty clipping path in `viewBox` space.
    Path(Vec<VectorPathCmd>, FillRule),
    /// Referenced `<clipPath>` has no visible geometry and clips out its entire target.
    Empty,
}

use nativeview_abi::norm_zero_f32 as norm_zero;

pub(super) fn node_href<'a>(node: Node<'a, 'a>) -> Option<&'a str> {
    node.attribute("href")
        .or_else(|| node.attribute((XLINK_NS, "href")))
}

/// Resolves `clip-path="url(#id)"` into [`ResolvedClip`] in `viewBox` space.
pub(super) fn resolve_clip_path<'a>(
    id: &str,
    builder: &mut Builder<'a>,
    element_transform: Affine2D,
) -> Result<ResolvedClip, SvgMarkupError> {
    let target = *builder.by_id
        .get(id)
        .ok_or_else(|| invalid("clip-path", &format!("url(#{id})")))?;
    builder.budget.charge_element(target)?;
    if !is_svg(target, "clipPath") {
        return Err(invalid("clip-path", &format!("url(#{id})")));
    }
    match target.attribute("clipPathUnits").map(str::trim) {
        None | Some("userSpaceOnUse") => {}
        Some(other) => return Err(invalid("clipPathUnits", other)),
    }
    let clip_tr = match target.attribute("transform") {
        Some(v) => element_transform * transform("transform", v)?,
        None => element_transform,
    };
    let mut fill_rule = parse_clip_rule(target)?;
    let mut out = Vec::new();
    collect_clip_children(target, builder, clip_tr, &mut fill_rule, &mut out, 0)?;
    if out.len() > MAX_SVG_CMDS {
        return Err(SvgMarkupError::TooLarge);
    }
    if out.is_empty() {
        Ok(ResolvedClip::Empty)
    } else {
        Ok(ResolvedClip::Path(out, fill_rule))
    }
}

fn parse_clip_rule(n: Node<'_, '_>) -> Result<FillRule, SvgMarkupError> {
    let mut rule = FillRule::NonZero;
    if let Some(v) = n.attribute("clip-rule") {
        rule = match v.trim() {
            "nonzero" => FillRule::NonZero,
            "evenodd" => FillRule::EvenOdd,
            _ => return Err(invalid("clip-rule", v)),
        };
    }
    if let Some(css) = n.attribute("style") {
        for decl in css.split(';') {
            if let Some((prop, val)) = decl.split_once(':')
                && prop.trim() == "clip-rule"
            {
                rule = match val.trim() {
                    "nonzero" => FillRule::NonZero,
                    "evenodd" => FillRule::EvenOdd,
                    _ => return Err(invalid("clip-rule", val)),
                };
            }
        }
    }
    Ok(rule)
}

fn collect_clip_children<'a>(
    parent: Node<'a, 'a>,
    builder: &mut Builder<'a>,
    base_transform: Affine2D,
    fill_rule: &mut FillRule,
    out: &mut Vec<VectorPathCmd>,
    depth: usize,
) -> Result<(), SvgMarkupError> {
    if depth > 16 {
        return Err(SvgMarkupError::TooLarge);
    }
    for child in parent.children() {
        builder.budget.charge_visit()?;
        if !child.is_element() {
            continue;
        }
        builder.budget.charge_attr_bytes(child)?;
        if !matches!(child.tag_name().namespace(), None | Some(SVG_NS)) {
            continue;
        }
        let name = child.tag_name().name();
        if matches!(name, "title" | "desc" | "metadata") {
            continue;
        }
        if child.attribute("display").is_some_and(|v| v.trim() == "none") {
            continue;
        }
        let child_tr = match child.attribute("transform") {
            Some(v) => base_transform * transform("transform", v)?,
            None => base_transform,
        };
        if parse_clip_rule(child)? == FillRule::EvenOdd {
            *fill_rule = FillRule::EvenOdd;
        }
        if name == "use" {
            let href = node_href(child)
                .ok_or_else(|| SvgMarkupError::UnsupportedElement("use".to_owned()))?;
            let target_id = href
                .trim()
                .strip_prefix('#')
                .filter(|id| !id.is_empty())
                .ok_or_else(|| invalid("href", href))?;
            let target = *builder.by_id.get(target_id).ok_or_else(|| invalid("href", href))?;
            let tx = child.attribute("x").map_or(Ok(0.0), |v| length("x", v))?;
            let ty = child.attribute("y").map_or(Ok(0.0), |v| length("y", v))?;
            let tr = if tx != 0.0 || ty != 0.0 {
                child_tr * Affine2D::new(1.0, 0.0, 0.0, 1.0, tx, ty)
            } else {
                child_tr
            };
            collect_clip_node(target, builder, tr, fill_rule, out, depth + 1)?;
        } else {
            collect_clip_node(child, builder, child_tr, fill_rule, out, depth + 1)?;
        }
    }
    Ok(())
}

fn collect_clip_node<'a>(
    node: Node<'a, 'a>,
    builder: &mut Builder<'a>,
    tr: Affine2D,
    fill_rule: &mut FillRule,
    out: &mut Vec<VectorPathCmd>,
    depth: usize,
) -> Result<(), SvgMarkupError> {
    builder.budget.charge_element(node)?;
    let name = node.tag_name().name();
    match name {
        "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {
            let mut cmds = build_geometry_path(node, name, &builder.limits)?;
            if !tr.is_identity() {
                transform_path(&mut cmds, tr);
            }
            if !cmds
                .iter()
                .all(|c| cmd_coords(*c).iter().all(|v| coord_valid(*v)))
            {
                return Err(SvgMarkupError::CoordinateOutOfRange);
            }
            out.extend(cmds);
            if out.len() > MAX_SVG_CMDS {
                return Err(SvgMarkupError::TooLarge);
            }
            Ok(())
        }
        "g" => collect_clip_children(node, builder, tr, fill_rule, out, depth + 1),
        _ => Err(SvgMarkupError::UnsupportedElement(name.to_owned())),
    }
}

/// Resolves `filter="url(#id)"` containing `<feGaussianBlur>` and/or `<feDropShadow>` into
/// innermost-first [`LayerEffect`]s preserving primitive execution order.
pub(super) fn resolve_filter<'a>(
    id: &str,
    builder: &mut Builder<'a>,
    element_transform: Affine2D,
    inherited_color: Option<ColorRgba>,
) -> Result<Vec<LayerEffect>, SvgMarkupError> {
    let target = *builder
        .by_id
        .get(id)
        .ok_or_else(|| invalid("filter", &format!("url(#{id})")))?;
    builder.budget.charge_element(target)?;
    if !is_svg(target, "filter") {
        return Err(invalid("filter", &format!("url(#{id})")));
    }
    let scale = if element_transform.is_identity() {
        1.0
    } else {
        element_transform
            .similarity_scale()
            .ok_or_else(|| SvgMarkupError::UnsupportedAttribute {
                element: "filter".to_owned(),
                attribute: "transform".to_owned(),
            })?
    };

    let mut layers: Vec<LayerEffect> = Vec::new();

    for child in target.children() {
        builder.budget.charge_visit()?;
        if !child.is_element() {
            continue;
        }
        builder.budget.charge_attr_bytes(child)?;
        if !matches!(child.tag_name().namespace(), None | Some(SVG_NS)) {
            continue;
        }
        let tag = child.tag_name().name();
        match tag {
            "feGaussianBlur" => {
                let sigma = parse_std_deviation(child.attribute("stdDeviation"), 0.0)?;
                let scaled = norm_zero(sigma * scale);
                if !scaled.is_finite() || scaled < 0.0 || scaled > MAX_SVG_FILTER_SIGMA {
                    return Err(SvgMarkupError::CoordinateOutOfRange);
                }
                if scaled > 0.0 {
                    if let Some(last) = layers.last_mut()
                        && last.drop_shadow.is_none()
                    {
                        let combined = last.blur_sigma.hypot(scaled);
                        if !combined.is_finite() || combined > MAX_SVG_FILTER_SIGMA {
                            return Err(SvgMarkupError::CoordinateOutOfRange);
                        }
                        last.blur_sigma = combined;
                    } else {
                        layers.push(LayerEffect::blur(scaled));
                    }
                }
            }
            "feDropShadow" => {
                let dx = child.attribute("dx").map_or(Ok(2.0), |v| length("dx", v))?;
                let dy = child.attribute("dy").map_or(Ok(2.0), |v| length("dy", v))?;
                let sigma = parse_std_deviation(child.attribute("stdDeviation"), 2.0)?;
                let mut flood_color = ColorRgba::BLACK;
                let mut flood_opacity = 1.0f32;
                let mut apply_prop = |k: &str, v: &str| -> Result<(), SvgMarkupError> {
                    let vt = v.trim();
                    match k {
                        "flood-color" => {
                            if vt.eq_ignore_ascii_case("currentColor") {
                                flood_color = inherited_color.unwrap_or(ColorRgba::BLACK);
                            } else {
                                flood_color = color(vt).ok_or_else(|| invalid("flood-color", v))?;
                            }
                        }
                        "flood-opacity" => flood_opacity = opacity("flood-opacity", v)?,
                        _ => {}
                    }
                    Ok(())
                };
                if let Some(v) = child.attribute("flood-color") {
                    apply_prop("flood-color", v)?;
                }
                if let Some(v) = child.attribute("flood-opacity") {
                    apply_prop("flood-opacity", v)?;
                }
                if let Some(css) = child.attribute("style") {
                    for decl in css.split(';') {
                        if let Some((prop, val)) = decl.split_once(':') {
                            apply_prop(prop.trim(), val.trim())?;
                        }
                    }
                }
                let a = (f32::from(flood_color.a) * flood_opacity).round() as u8;
                let sdx = norm_zero(element_transform.a * dx + element_transform.c * dy);
                let sdy = norm_zero(element_transform.b * dx + element_transform.d * dy);
                let ssigma = norm_zero(sigma * scale);
                if !coord_valid(sdx)
                    || !coord_valid(sdy)
                    || !ssigma.is_finite()
                    || ssigma < 0.0
                    || ssigma > MAX_SVG_FILTER_SIGMA
                {
                    return Err(SvgMarkupError::CoordinateOutOfRange);
                }
                if a > 0 {
                    let sh = DropShadow {
                        dx: sdx,
                        dy: sdy,
                        sigma: ssigma,
                        color: ColorRgba { a, ..flood_color },
                    };
                    if let Some(last) = layers.last_mut()
                        && last.drop_shadow.is_none()
                    {
                        // `LayerEffect` executes `blur -> drop_shadow`, so a preceding blur merges cleanly.
                        last.drop_shadow = Some(sh);
                    } else {
                        layers.push(LayerEffect::drop_shadow(sh));
                    }
                }
            }
            "title" | "desc" | "metadata" => {}
            _ => return Err(SvgMarkupError::UnsupportedElement(tag.to_owned())),
        }
    }

    Ok(layers)
}

fn parse_std_deviation(raw: Option<&str>, default: f32) -> Result<f32, SvgMarkupError> {
    let Some(v) = raw else {
        return Ok(default);
    };
    let nums = number_list("stdDeviation", v)?;
    match *nums.as_slice() {
        [s] if s >= 0.0 => Ok(s),
        [sx, sy] if sx >= 0.0 && sy >= 0.0 && (sx - sy).abs() <= 1e-4 => Ok(sx),
        _ => Err(invalid("stdDeviation", v)),
    }
}
