//! Symbolic filter-DAG lowering from `usvg::filter::Filter` (`filtra_types`) into
//! `nativeview_svg::LayerEffect` (`blur_sigma` + optional `DropShadow`).
//!
//! Recognizes:
//! - `<feDropShadow>` / CSS `drop-shadow(...)`
//! - `<feGaussianBlur>` / CSS `blur(...)`
//! - Figma Layer Blur (`feFlood(0) -> feBlend(Normal, SourceGraphic) -> feGaussianBlur`)
//! - Figma Drop Shadow (`feFlood(0) -> feColorMatrix(hardAlpha) -> feOffset -> feGaussianBlur
//!   -> [feComposite(out)] -> feColorMatrix(RGBA) -> feBlend -> feBlend(SourceGraphic)`)
//! - Classic SVG 1.1 Drop Shadow (`SourceAlpha -> feGaussianBlur / feOffset -> feFlood +
//!   feComposite(in)` or `feComponentTransfer(feFuncA linear)` -> `feMerge` / `feComposite(over)`
//!   / `feBlend(normal)`)
//! - Combined Drop Shadow + Foreground Blur chains
//!
//! Rejects any filter primitive or graph topology that cannot be faithfully represented by
//! `LayerEffect` so visuals are never silently dropped or distorted.

use nativeview_svg::{
    Affine2D, ColorRgba, DropShadow, LayerEffect, MAX_SVG_FILTER_SIGMA, MAX_SVG_MORPHOLOGY_RADIUS,
    MorphologyEffect, MorphologyOperator,
};
use usvg::filtra_types::{
    BlendMode, Color as FiltraColor, CompositeOperator, Input, MorphologyOperator as FiltraMorphOp,
    Node, Primitive, TransferFunction,
};

use crate::color_matrix;
use crate::paint::{norm_zero, SENTINEL_A_RGB, SENTINEL_B_RGB};

const EPS: f32 = 1e-3;

#[derive(Debug, Clone)]
enum FilterExpr {
    /// Fully transparent buffer (`feFlood` with zero alpha).
    Transparent,
    /// Solid flood color (`feFlood` with `a > 0`).
    Flood(ColorRgba),
    /// Source graphic with zero or more innermost-first [`LayerEffect`]s.
    Graphic(Vec<LayerEffect>),
    /// Shadow silhouette derived from `SourceAlpha`.
    Shadow {
        dx: f32,
        dy: f32,
        sigma: f32,
        spread: f32,
        color: ColorRgba,
        is_alpha_mask: bool,
    },
}

fn push_layer_effect(layers: &mut Vec<LayerEffect>, effect: LayerEffect) -> Result<(), String> {
    if !effect.is_active() { return Ok(()); }
    if !effect.blur_sigma.is_finite() || effect.blur_sigma < 0.0 || effect.blur_sigma > MAX_SVG_FILTER_SIGMA {
        return Err("invalid or oversized blur sigma in SVG <filter>".to_owned());
    }
    if let Some(m) = effect.morphology
        && (!m.rx.is_finite() || !m.ry.is_finite() || m.rx < 0.0 || m.ry < 0.0
            || m.rx > MAX_SVG_MORPHOLOGY_RADIUS || m.ry > MAX_SVG_MORPHOLOGY_RADIUS)
    {
        return Err("invalid or oversized morphology radius in SVG <filter>".to_owned());
    }
    if !effect.shadow_spread.is_finite() || effect.shadow_spread.abs() > MAX_SVG_MORPHOLOGY_RADIUS {
        return Err("invalid or oversized shadow spread in SVG <filter>".to_owned());
    }
    if let Some(sh) = effect.drop_shadow
        && (!sh.dx.is_finite() || !sh.dy.is_finite() || !sh.sigma.is_finite()
            || sh.sigma < 0.0 || sh.sigma > MAX_SVG_FILTER_SIGMA)
    {
        return Err("invalid or oversized drop-shadow parameters in SVG <filter>".to_owned());
    }
    if let Some(last) = layers.last_mut()
        && last.opacity == 1.0 && effect.opacity == 1.0
        && last.drop_shadow.is_none() && effect.morphology.is_none()
    {
        let merged_blur = last.blur_sigma.hypot(effect.blur_sigma);
        if merged_blur.is_finite() && merged_blur <= MAX_SVG_FILTER_SIGMA {
            last.blur_sigma = norm_zero(merged_blur);
            if effect.drop_shadow.is_some() {
                last.drop_shadow = effect.drop_shadow;
                last.shadow_spread = norm_zero(effect.shadow_spread);
            }
            return Ok(());
        }
    }
    layers.push(effect);
    Ok(())
}

pub(crate) fn lower_group_filters(
    filters: &[std::sync::Arc<usvg::filter::Filter>],
    probe_b_filters: Option<&[std::sync::Arc<usvg::filter::Filter>]>,
    group_opacity: f32,
    abs_transform: Affine2D,
) -> Result<Vec<LayerEffect>, String> {
    let mut layers: Vec<LayerEffect> = Vec::new();
    for (idx, filter) in filters.iter().enumerate() {
        let filter_b = probe_b_filters.filter(|fb| fb.len() == filters.len())
            .and_then(|fb| fb.get(idx)).map(std::sync::Arc::as_ref);
        for effect in lower_single_filter(filter, filter_b, abs_transform)? {
            push_layer_effect(&mut layers, effect)?;
        }
    }
    if group_opacity < 1.0 {
        if let Some(outer) = layers.last_mut() { outer.opacity = (outer.opacity * group_opacity).clamp(0.0, 1.0); }
        else { layers.push(LayerEffect::opacity(group_opacity)); }
    }
    Ok(layers)
}

fn lower_single_filter(
    filter: &usvg::filter::Filter,
    probe_b: Option<&usvg::filter::Filter>,
    abs_transform: Affine2D,
) -> Result<Vec<LayerEffect>, String> {
    let nodes = filter.nodes();
    if nodes.is_empty() { return Ok(Vec::new()); }
    let nodes_b = probe_b.map(|fb| fb.nodes()).filter(|nb| nb.len() == nodes.len());
    let reachable = mark_reachable(nodes);
    let mut values: Vec<Option<FilterExpr>> = vec![None; nodes.len()];
    for (idx, node) in nodes.iter().enumerate() {
        if reachable[idx] {
            values[idx] = Some(eval_node(node, nodes_b.and_then(|nb| nb.get(idx)), &values, abs_transform)?);
        }
    }
    let final_expr = values.pop().flatten().ok_or_else(|| "empty SVG <filter> output".to_owned())?;
    match final_expr {
        FilterExpr::Graphic(raw_layers) => {
            let mut out = Vec::with_capacity(raw_layers.len());
            for layer in raw_layers {
                let ds = layer.drop_shadow.filter(|s| s.color.a > 0).map(|sh| DropShadow {
                    dx: norm_zero(sh.dx), dy: norm_zero(sh.dy), sigma: norm_zero(sh.sigma), color: sh.color,
                });
                let morph = layer.morphology.filter(|m| m.is_active())
                    .map(|m| MorphologyEffect { operator: m.operator, rx: norm_zero(m.rx), ry: norm_zero(m.ry) });
                let normalized = LayerEffect {
                    opacity: layer.opacity,
                    blur_sigma: norm_zero(layer.blur_sigma),
                    drop_shadow: ds,
                    morphology: morph,
                    shadow_spread: if ds.is_some() { norm_zero(layer.shadow_spread) } else { 0.0 },
                };
                push_layer_effect(&mut out, normalized)?;
            }
            Ok(out)
        }
        _ => Err("unsupported SVG <filter> graph: final output does not composite SourceGraphic".to_owned()),
    }
}

fn mark_reachable(nodes: &[Node<usvg::Group>]) -> Vec<bool> {
    let mut reachable = vec![false; nodes.len()];
    if nodes.is_empty() { return reachable; }
    let mut stack = vec![nodes.len() - 1];
    while let Some(idx) = stack.pop() {
        if reachable[idx] { continue; }
        reachable[idx] = true;
        for input in &nodes[idx].inputs {
            if let Input::Result(dep) = *input && dep < nodes.len() && !reachable[dep] { stack.push(dep); }
        }
    }
    reachable
}

fn resolve_input(input: Input, values: &[Option<FilterExpr>]) -> Result<FilterExpr, String> {
    match input {
        Input::SourceGraphic => Ok(FilterExpr::Graphic(Vec::new())),
        Input::SourceAlpha => Ok(FilterExpr::Shadow {
            dx: 0.0, dy: 0.0, sigma: 0.0, spread: 0.0, color: ColorRgba::BLACK, is_alpha_mask: true,
        }),
        Input::Result(idx) => values.get(idx).and_then(Clone::clone)
            .ok_or_else(|| format!("unresolved SVG <filter> primitive input #{idx}")),
    }
}

fn similarity_scale_for_filter(abs_transform: Affine2D) -> Result<f32, String> {
    abs_transform.similarity_scale().ok_or_else(|| {
        "unsupported anisotropic transform on filtered SVG group (non-uniform scale or skew)".to_owned()
    })
}

fn transform_offset(abs_transform: Affine2D, dx: f32, dy: f32) -> (f32, f32) {
    (abs_transform.a * dx + abs_transform.c * dy, abs_transform.b * dx + abs_transform.d * dy)
}

fn filtra_color_to_rgba(c: FiltraColor, opacity: f32, probe_b: Option<FiltraColor>) -> ColorRgba {
    let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, b, a) = (u(c.r), u(c.g), u(c.b), u(c.a.clamp(0.0, 1.0) * opacity.clamp(0.0, 1.0)));
    if let Some(cb) = probe_b && (r, g, b) == SENTINEL_A_RGB && (u(cb.r), u(cb.g), u(cb.b)) == SENTINEL_B_RGB {
        return ColorRgba::rgba(0, 0, 0, a);
    }
    ColorRgba::rgba(r, g, b, a)
}

fn isotropic_sigma(sx: f32, sy: f32, primitive_name: &str) -> Result<f32, String> {
    if !sx.is_finite() || !sy.is_finite() || sx < 0.0 || sy < 0.0 {
        return Err(format!("invalid stdDeviation on <{primitive_name}>"));
    }
    if (sx - sy).abs() > EPS {
        return Err(format!("unsupported anisotropic stdDeviation ({sx}, {sy}) on <{primitive_name}>"));
    }
    Ok(sx)
}

fn mul_alpha(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b) + 127) / 255) as u8
}

fn compose_over(top: FilterExpr, bottom: FilterExpr) -> Result<FilterExpr, String> {
    match (top, bottom) {
        (x, FilterExpr::Transparent) | (FilterExpr::Transparent, x) => Ok(x),
        (
            FilterExpr::Graphic(mut layers),
            FilterExpr::Shadow {
                dx,
                dy,
                sigma,
                spread,
                color,
                ..
            },
        ) if layers.last().is_none_or(|l| l.drop_shadow.is_none()) => {
            if color.a > 0 {
                push_layer_effect(
                    &mut layers,
                    LayerEffect::drop_shadow_with_spread(
                        DropShadow {
                            dx,
                            dy,
                            sigma,
                            color,
                        },
                        spread,
                    ),
                )?;
            }
            Ok(FilterExpr::Graphic(layers))
        }
        _ => Err(
            "unsupported SVG <filter> compositing order (expected SourceGraphic over drop shadow)"
                .to_owned(),
        ),
    }
}

fn eval_node(
    node: &Node<usvg::Group>,
    probe_b: Option<&Node<usvg::Group>>,
    values: &[Option<FilterExpr>],
    abs_transform: Affine2D,
) -> Result<FilterExpr, String> {
    let input_at = |i: usize| -> Result<FilterExpr, String> {
        let inp = node.inputs.get(i).copied().unwrap_or(Input::SourceGraphic);
        resolve_input(inp, values)
    };

    match &node.primitive {
        Primitive::Flood(f) => {
            let color_b = match probe_b.map(|n| &n.primitive) {
                Some(Primitive::Flood(fb)) => Some(fb.color),
                _ => None,
            };
            let c = filtra_color_to_rgba(f.color, f.opacity, color_b);
            if c.a == 0 {
                Ok(FilterExpr::Transparent)
            } else {
                Ok(FilterExpr::Flood(c))
            }
        }
        Primitive::DropShadow(ds) => {
            let FilterExpr::Graphic(mut layers) = input_at(0)? else {
                return Err(
                    "unsupported <feDropShadow> input (expected SourceGraphic)".to_owned(),
                );
            };
            let sigma = isotropic_sigma(ds.std_dev_x, ds.std_dev_y, "feDropShadow")?;
            let scale = if sigma > 0.0 || ds.dx != 0.0 || ds.dy != 0.0 {
                similarity_scale_for_filter(abs_transform)?
            } else {
                1.0
            };
            let (dx, dy) = transform_offset(abs_transform, ds.dx, ds.dy);
            let color_b = match probe_b.map(|n| &n.primitive) {
                Some(Primitive::DropShadow(dsb)) => Some(dsb.color),
                _ => None,
            };
            let color = filtra_color_to_rgba(ds.color, ds.opacity, color_b);
            if color.a > 0 {
                push_layer_effect(
                    &mut layers,
                    LayerEffect::drop_shadow(DropShadow {
                        dx,
                        dy,
                        sigma: sigma * scale,
                        color,
                    }),
                )?;
            }
            Ok(FilterExpr::Graphic(layers))
        }
        Primitive::GaussianBlur(gb) => {
            let sigma = isotropic_sigma(gb.std_dev_x, gb.std_dev_y, "feGaussianBlur")?;
            let scaled = if sigma > 0.0 {
                sigma * similarity_scale_for_filter(abs_transform)?
            } else {
                0.0
            };
            match input_at(0)? {
                FilterExpr::Transparent => Ok(FilterExpr::Transparent),
                FilterExpr::Graphic(mut layers) => {
                    if scaled > 0.0 {
                        push_layer_effect(&mut layers, LayerEffect::blur(scaled))?;
                    }
                    Ok(FilterExpr::Graphic(layers))
                }
                FilterExpr::Shadow {
                    dx,
                    dy,
                    sigma: s,
                    spread,
                    color,
                    is_alpha_mask,
                } => Ok(FilterExpr::Shadow {
                    dx,
                    dy,
                    sigma: s.hypot(scaled),
                    spread,
                    color,
                    is_alpha_mask,
                }),
                FilterExpr::Flood(_) => {
                    Err("unsupported <feGaussianBlur> applied to solid <feFlood>".to_owned())
                }
            }
        }
        Primitive::Offset(off) => {
            let (tdx, tdy) = transform_offset(abs_transform, off.dx, off.dy);
            match input_at(0)? {
                FilterExpr::Transparent => Ok(FilterExpr::Transparent),
                FilterExpr::Shadow {
                    dx,
                    dy,
                    sigma,
                    spread,
                    color,
                    is_alpha_mask,
                } => Ok(FilterExpr::Shadow {
                    dx: dx + tdx,
                    dy: dy + tdy,
                    sigma,
                    spread,
                    color,
                    is_alpha_mask,
                }),
                g @ FilterExpr::Graphic(_) if tdx == 0.0 && tdy == 0.0 => Ok(g),
                _ => Err("unsupported <feOffset> applied directly to SourceGraphic".to_owned()),
            }
        }
        Primitive::ColorMatrix(cm) => {
            let input = input_at(0)?;
            if color_matrix::is_identity(*cm) {
                return Ok(input);
            }
            let FilterExpr::Shadow {
                dx,
                dy,
                sigma,
                spread,
                color,
                is_alpha_mask,
            } = input
            else {
                return Err("unsupported <feColorMatrix> applied to SourceGraphic".to_owned());
            };
            let (color, is_alpha_mask) = color_matrix::eval_shadow(color, is_alpha_mask, *cm)?;
            Ok(FilterExpr::Shadow {
                dx,
                dy,
                sigma,
                spread,
                color,
                is_alpha_mask,
            })
        }
        Primitive::Morphology(m) => {
            if !m.radius_x.is_finite()
                || !m.radius_y.is_finite()
                || m.radius_x < 0.0
                || m.radius_y < 0.0
            {
                return Err("invalid radius on <feMorphology>".to_owned());
            }
            let scale = if m.radius_x > 0.0 || m.radius_y > 0.0 {
                similarity_scale_for_filter(abs_transform)?
            } else {
                1.0
            };
            let rx = norm_zero(m.radius_x * scale);
            let ry = norm_zero(m.radius_y * scale);
            if rx > MAX_SVG_MORPHOLOGY_RADIUS || ry > MAX_SVG_MORPHOLOGY_RADIUS {
                return Err("oversized radius on <feMorphology>".to_owned());
            }
            let op = match m.operator {
                FiltraMorphOp::Erode => MorphologyOperator::Erode,
                FiltraMorphOp::Dilate => MorphologyOperator::Dilate,
            };
            match input_at(0)? {
                FilterExpr::Transparent => Ok(FilterExpr::Transparent),
                FilterExpr::Graphic(mut layers) => {
                    if rx > 0.0 || ry > 0.0 {
                        push_layer_effect(&mut layers, LayerEffect::morphology(op, rx, ry))?;
                    }
                    Ok(FilterExpr::Graphic(layers))
                }
                FilterExpr::Shadow {
                    dx,
                    dy,
                    sigma,
                    spread,
                    color,
                    is_alpha_mask,
                } if sigma == 0.0 && (rx - ry).abs() <= EPS => {
                    let delta = match op {
                        MorphologyOperator::Dilate => rx,
                        MorphologyOperator::Erode => -rx,
                    };
                    let next_spread = norm_zero(spread + delta);
                    if next_spread.abs() > MAX_SVG_MORPHOLOGY_RADIUS {
                        return Err("oversized cumulative spread on <feMorphology>".to_owned());
                    }
                    Ok(FilterExpr::Shadow {
                        dx,
                        dy,
                        sigma,
                        spread: next_spread,
                        color,
                        is_alpha_mask,
                    })
                }
                _ => Err("unsupported <feMorphology> input or anisotropic shadow spread".to_owned()),
            }
        }
        Primitive::ComponentTransfer(ct) => match input_at(0)? {
            FilterExpr::Shadow {
                dx,
                dy,
                sigma,
                spread,
                color,
                is_alpha_mask,
            } if matches!(ct.red, TransferFunction::Identity)
                && matches!(ct.green, TransferFunction::Identity)
                && matches!(ct.blue, TransferFunction::Identity) =>
            {
                match ct.alpha {
                    TransferFunction::Identity => Ok(FilterExpr::Shadow {
                        dx,
                        dy,
                        sigma,
                        spread,
                        color,
                        is_alpha_mask,
                    }),
                    TransferFunction::Linear { slope, intercept }
                        if slope.is_finite()
                            && slope >= 0.0
                            && intercept.is_finite()
                            && intercept.abs() <= EPS =>
                    {
                        let a = ((f32::from(color.a) / 255.0) * slope.clamp(0.0, 1.0) * 255.0)
                            .round() as u8;
                        Ok(FilterExpr::Shadow {
                            dx,
                            dy,
                            sigma,
                            spread,
                            color: ColorRgba { a, ..color },
                            is_alpha_mask: false,
                        })
                    }
                    _ => Err("unsupported <feComponentTransfer> alpha transfer function".to_owned()),
                }
            }
            _ => Err("unsupported SVG filter primitive <feComponentTransfer>".to_owned()),
        },
        Primitive::Composite(comp) => {
            let in1 = input_at(0)?;
            let in2 = input_at(1)?;
            match comp.operator {
                CompositeOperator::Over => compose_over(in1, in2),
                CompositeOperator::In => match (in1, in2) {
                    (FilterExpr::Transparent, _) | (_, FilterExpr::Transparent) => {
                        Ok(FilterExpr::Transparent)
                    }
                    (
                        FilterExpr::Flood(c),
                        FilterExpr::Shadow {
                            dx,
                            dy,
                            sigma,
                            spread,
                            color,
                            ..
                        },
                    ) => Ok(FilterExpr::Shadow {
                        dx,
                        dy,
                        sigma,
                        spread,
                        color: ColorRgba::rgba(c.r, c.g, c.b, mul_alpha(c.a, color.a)),
                        is_alpha_mask: false,
                    }),
                    _ => Err("unsupported <feComposite operator=\"in\"> inputs".to_owned()),
                },
                CompositeOperator::Out => match (in1, in2) {
                    // Figma drop-shadow clip-out: `feComposite in2="hardAlpha" operator="out"`.
                    (
                        s @ FilterExpr::Shadow { .. },
                        FilterExpr::Shadow {
                            dx,
                            dy,
                            sigma,
                            is_alpha_mask: true,
                            ..
                        },
                    ) if dx == 0.0 && dy == 0.0 && sigma == 0.0 => Ok(s),
                    _ => Err("unsupported <feComposite operator=\"out\"> inputs".to_owned()),
                },
                other => Err(format!(
                    "unsupported <feComposite operator=\"{other:?}\"> in SVG <filter>"
                )),
            }
        }
        Primitive::Blend(b) => {
            if b.mode != BlendMode::Normal || b.no_composite {
                return Err(format!(
                    "unsupported <feBlend mode=\"{}\"> in SVG <filter>",
                    b.mode.keyword()
                ));
            }
            compose_over(input_at(0)?, input_at(1)?)
        }
        Primitive::Merge(_) => {
            let mut acc = FilterExpr::Transparent;
            for &inp in &node.inputs {
                let top = resolve_input(inp, values)?;
                acc = compose_over(top, acc)?;
            }
            Ok(acc)
        }
        other => Err(format!(
            "unsupported SVG filter primitive <{}>",
            unsupported_primitive_name(other)
        )),
    }
}

fn unsupported_primitive_name(p: &Primitive<usvg::Group>) -> &'static str {
    match p {
        Primitive::ConvolveMatrix(_) => "feConvolveMatrix",
        Primitive::DiffuseLighting(_) => "feDiffuseLighting",
        Primitive::DisplacementMap(_) => "feDisplacementMap",
        Primitive::Image(_) => "feImage",
        Primitive::Morphology(_) => "feMorphology",
        Primitive::SpecularLighting(_) => "feSpecularLighting",
        Primitive::Tile(_) => "feTile",
        Primitive::Turbulence(_) => "feTurbulence",
        _ => "filterPrimitive",
    }
}

#[cfg(test)]
mod tests {
    use nativeview_svg::{LayerEffect, MorphologyOperator, SvgItem};
    use crate::{fonts::AppFonts, lower::lower_via_usvg};

    fn lower_layers(defs: &str, filter_attr: &str) -> Vec<LayerEffect> {
        let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs>{defs}</defs><g filter="{filter_attr}"><rect x="10" y="10" width="40" height="40" fill="#ff0000"/></g></svg>"##);
        let pic = lower_via_usvg(&svg, &AppFonts::of("".as_ref())).expect("filter SVG must lower");
        let (mut out, owned) = (Vec::new(), pic.items());
        let mut items: &[SvgItem] = owned.as_ref();
        while let [SvgItem::Layer { effect, children }] = items { out.push(*effect); items = children.as_ref(); }
        out
    }

    #[test]
    fn single_filter_blur_then_drop_shadow_merges_and_drop_shadow_then_blur_nests() {
        let merged = lower_layers(r##"<filter id="f"><feGaussianBlur stdDeviation="2"/><feDropShadow dx="3" dy="4" stdDeviation="5" flood-color="#000000" flood-opacity="0.5"/></filter>"##, "url(#f)");
        assert_eq!(merged.len(), 1);
        assert!((merged[0].blur_sigma - 2.0).abs() < 1e-3);
        let sh = merged[0].drop_shadow.expect("merged drop shadow");
        assert!((sh.dx - 3.0).abs() < 1e-3 && (sh.dy - 4.0).abs() < 1e-3 && (sh.sigma - 5.0).abs() < 1e-3);

        let nested = lower_layers(r##"<filter id="f"><feDropShadow dx="3" dy="4" stdDeviation="5" flood-color="#000000" flood-opacity="0.5"/><feGaussianBlur stdDeviation="2"/></filter>"##, "url(#f)");
        assert_eq!(nested.len(), 2);
        assert!((nested[0].blur_sigma - 2.0).abs() < 1e-3 && nested[0].drop_shadow.is_none());
        assert_eq!(nested[1].blur_sigma, 0.0);
        let ish = nested[1].drop_shadow.expect("inner drop shadow");
        assert!((ish.dx - 3.0).abs() < 1e-3 && (ish.dy - 4.0).abs() < 1e-3 && (ish.sigma - 5.0).abs() < 1e-3);
    }

    #[test]
    fn filter_list_merges_blur_then_shadow_and_nests_shadow_then_blur() {
        let defs = r##"<filter id="b"><feGaussianBlur stdDeviation="3"/></filter><filter id="b2"><feGaussianBlur stdDeviation="4"/></filter><filter id="s"><feDropShadow dx="2" dy="6" stdDeviation="4" flood-color="#000000"/></filter>"##;
        let merged = lower_layers(defs, "url(#b) url(#s)");
        assert_eq!(merged.len(), 1);
        assert!((merged[0].blur_sigma - 3.0).abs() < 1e-3 && merged[0].drop_shadow.is_some());

        let nested = lower_layers(defs, "url(#s) url(#b)");
        assert_eq!(nested.len(), 2);
        assert!((nested[0].blur_sigma - 3.0).abs() < 1e-3 && nested[0].drop_shadow.is_none());
        assert!(nested[1].blur_sigma == 0.0 && nested[1].drop_shadow.is_some());

        let quad = lower_layers(defs, "url(#b) url(#b2)");
        assert_eq!(quad.len(), 1);
        assert!((quad[0].blur_sigma - 5.0).abs() < 1e-3);
    }

    #[test]
    fn fe_morphology_lowers_foreground_and_shadow_spread() {
        let dilate = lower_layers(r##"<filter id="m"><feMorphology operator="dilate" radius="2 3"/></filter>"##, "url(#m)");
        assert_eq!(dilate.len(), 1);
        let m = dilate[0].morphology.expect("dilate morphology");
        assert_eq!(m.operator, MorphologyOperator::Dilate);
        assert!((m.rx - 2.0).abs() < 1e-3 && (m.ry - 3.0).abs() < 1e-3);

        let eb = lower_layers(r##"<filter id="eb"><feMorphology operator="erode" radius="1.5"/><feGaussianBlur stdDeviation="2"/></filter>"##, "url(#eb)");
        assert_eq!(eb.len(), 1);
        assert_eq!(eb[0].morphology.expect("erode").operator, MorphologyOperator::Erode);
        assert!((eb[0].blur_sigma - 2.0).abs() < 1e-3);

        let sp = lower_layers(
            r##"<filter id="sp"><feMorphology in="SourceAlpha" operator="dilate" radius="2" result="exp"/><feOffset in="exp" dx="0" dy="4" result="off"/><feGaussianBlur in="off" stdDeviation="3" result="blur"/><feFlood flood-color="#000000" flood-opacity="0.5" result="fl"/><feComposite in="fl" in2="blur" operator="in" result="sh"/><feMerge><feMergeNode in="sh"/><feMergeNode in="SourceGraphic"/></feMerge></filter>"##,
            "url(#sp)",
        );
        assert_eq!(sp.len(), 1);
        assert!(sp[0].drop_shadow.is_some() && (sp[0].shadow_spread - 2.0).abs() < 1e-3);
    }
}
