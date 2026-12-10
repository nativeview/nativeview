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

use nativeview_svg::{Affine2D, ColorRgba, DropShadow, LayerEffect};
use usvg::filtra_types::{
    BlendMode, Color as FiltraColor, ColorMatrix, CompositeOperator, Input, Node, Primitive,
    TransferFunction,
};

use crate::paint::{norm_zero, SENTINEL_A_RGB, SENTINEL_B_RGB};

const EPS: f32 = 1e-3;

#[derive(Debug, Clone, Copy)]
enum FilterExpr {
    /// Fully transparent buffer (`feFlood` with zero alpha).
    Transparent,
    /// Solid flood color (`feFlood` with `a > 0`).
    Flood(ColorRgba),
    /// Source graphic (possibly blurred and/or carrying a drop shadow).
    Graphic {
        blur_sigma: f32,
        drop_shadow: Option<DropShadow>,
    },
    /// Shadow silhouette derived from `SourceAlpha`.
    Shadow {
        dx: f32,
        dy: f32,
        sigma: f32,
        color: ColorRgba,
        is_alpha_mask: bool,
    },
}

/// Lowers a `usvg` filter list attached to a group into one or more [`LayerEffect`]s (innermost
/// first). Combining into a single [`LayerEffect`] is preferred whenever possible; multiple
/// stacked drop shadows produce nested layers.
pub(crate) fn lower_group_filters(
    filters: &[std::sync::Arc<usvg::filter::Filter>],
    probe_b_filters: Option<&[std::sync::Arc<usvg::filter::Filter>]>,
    group_opacity: f32,
    abs_transform: Affine2D,
) -> Result<Vec<LayerEffect>, String> {
    let mut layers: Vec<LayerEffect> = Vec::new();
    for (idx, filter) in filters.iter().enumerate() {
        let filter_b = probe_b_filters
            .filter(|fb| fb.len() == filters.len())
            .and_then(|fb| fb.get(idx))
            .map(std::sync::Arc::as_ref);
        let effect = lower_single_filter(filter, filter_b, abs_transform)?;
        if !effect.is_active() {
            continue;
        }
        if let Some(last) = layers.last_mut() {
            // Merge blur onto an existing layer only if it doesn't already conflict with a shadow.
            if last.drop_shadow.is_none() && effect.drop_shadow.is_some() && last.blur_sigma == 0.0
            {
                last.drop_shadow = effect.drop_shadow;
                last.blur_sigma = effect.blur_sigma;
                continue;
            }
            if effect.drop_shadow.is_none() && effect.blur_sigma > 0.0 {
                last.blur_sigma =
                    (last.blur_sigma * last.blur_sigma + effect.blur_sigma * effect.blur_sigma)
                        .sqrt();
                continue;
            }
        }
        layers.push(effect);
    }

    if group_opacity < 1.0 {
        if let Some(outer) = layers.last_mut() {
            outer.opacity = (outer.opacity * group_opacity).clamp(0.0, 1.0);
        } else {
            layers.push(LayerEffect::opacity(group_opacity));
        }
    }

    Ok(layers)
}

fn lower_single_filter(
    filter: &usvg::filter::Filter,
    probe_b: Option<&usvg::filter::Filter>,
    abs_transform: Affine2D,
) -> Result<LayerEffect, String> {
    let nodes = filter.nodes();
    if nodes.is_empty() {
        return Ok(LayerEffect::default());
    }
    let nodes_b = probe_b
        .map(|fb| fb.nodes())
        .filter(|nb| nb.len() == nodes.len());

    let reachable = mark_reachable(nodes);
    let mut values: Vec<Option<FilterExpr>> = vec![None; nodes.len()];

    for (idx, node) in nodes.iter().enumerate() {
        if !reachable[idx] {
            continue;
        }
        let node_b = nodes_b.and_then(|nb| nb.get(idx));
        let expr = eval_node(node, node_b, &values, abs_transform)?;
        values[idx] = Some(expr);
    }

    let final_expr = values
        .last()
        .and_then(|v| *v)
        .ok_or_else(|| "empty SVG <filter> output".to_owned())?;

    match final_expr {
        FilterExpr::Graphic {
            blur_sigma,
            drop_shadow,
        } => {
            if !blur_sigma.is_finite() || blur_sigma < 0.0 {
                return Err("non-finite blur sigma in SVG <filter>".to_owned());
            }
            let drop_shadow = drop_shadow.filter(|s| s.color.a > 0);
            if let Some(sh) = drop_shadow
                && (!sh.dx.is_finite()
                    || !sh.dy.is_finite()
                    || !sh.sigma.is_finite()
                    || sh.sigma < 0.0)
            {
                return Err("non-finite drop-shadow parameters in SVG <filter>".to_owned());
            }
            Ok(LayerEffect {
                opacity: 1.0,
                blur_sigma: norm_zero(blur_sigma),
                drop_shadow: drop_shadow.map(|sh| DropShadow {
                    dx: norm_zero(sh.dx),
                    dy: norm_zero(sh.dy),
                    sigma: norm_zero(sh.sigma),
                    color: sh.color,
                }),
            })
        }
        _ => Err(
            "unsupported SVG <filter> graph: final output does not composite SourceGraphic"
                .to_owned(),
        ),
    }
}

fn mark_reachable(nodes: &[Node<usvg::Group>]) -> Vec<bool> {
    let mut reachable = vec![false; nodes.len()];
    if nodes.is_empty() {
        return reachable;
    }
    let mut stack = vec![nodes.len() - 1];
    while let Some(idx) = stack.pop() {
        if reachable[idx] {
            continue;
        }
        reachable[idx] = true;
        for input in &nodes[idx].inputs {
            if let Input::Result(dep) = *input
                && dep < nodes.len()
                && !reachable[dep]
            {
                stack.push(dep);
            }
        }
    }
    reachable
}

fn resolve_input(input: Input, values: &[Option<FilterExpr>]) -> Result<FilterExpr, String> {
    match input {
        Input::SourceGraphic => Ok(FilterExpr::Graphic {
            blur_sigma: 0.0,
            drop_shadow: None,
        }),
        Input::SourceAlpha => Ok(FilterExpr::Shadow {
            dx: 0.0,
            dy: 0.0,
            sigma: 0.0,
            color: ColorRgba::BLACK,
            is_alpha_mask: true,
        }),
        Input::Result(idx) => values
            .get(idx)
            .and_then(|v| *v)
            .ok_or_else(|| format!("unresolved SVG <filter> primitive input #{idx}")),
    }
}

fn similarity_scale_for_filter(abs_transform: Affine2D) -> Result<f32, String> {
    abs_transform.similarity_scale().ok_or_else(|| {
        "unsupported anisotropic transform on filtered SVG group (non-uniform scale or skew)"
            .to_owned()
    })
}

fn transform_offset(abs_transform: Affine2D, dx: f32, dy: f32) -> (f32, f32) {
    (
        abs_transform.a * dx + abs_transform.c * dy,
        abs_transform.b * dx + abs_transform.d * dy,
    )
}

fn filtra_color_to_rgba(
    c: FiltraColor,
    opacity: f32,
    probe_b: Option<FiltraColor>,
) -> ColorRgba {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (c.a.clamp(0.0, 1.0) * opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    if let Some(cb) = probe_b {
        let rb = (cb.r.clamp(0.0, 1.0) * 255.0).round() as u8;
        let gb = (cb.g.clamp(0.0, 1.0) * 255.0).round() as u8;
        let bb = (cb.b.clamp(0.0, 1.0) * 255.0).round() as u8;
        if (r, g, b) == SENTINEL_A_RGB && (rb, gb, bb) == SENTINEL_B_RGB {
            return ColorRgba::rgba(0, 0, 0, a);
        }
    }
    ColorRgba::rgba(r, g, b, a)
}

fn isotropic_sigma(sx: f32, sy: f32, primitive_name: &str) -> Result<f32, String> {
    if !sx.is_finite() || !sy.is_finite() || sx < 0.0 || sy < 0.0 {
        return Err(format!("invalid stdDeviation on <{primitive_name}>"));
    }
    if (sx - sy).abs() > EPS {
        return Err(format!(
            "unsupported anisotropic stdDeviation ({sx}, {sy}) on <{primitive_name}>"
        ));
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
            FilterExpr::Graphic {
                blur_sigma,
                drop_shadow: None,
            },
            FilterExpr::Shadow {
                dx,
                dy,
                sigma,
                color,
                ..
            },
        ) => Ok(FilterExpr::Graphic {
            blur_sigma,
            drop_shadow: (color.a > 0).then_some(DropShadow {
                dx,
                dy,
                sigma,
                color,
            }),
        }),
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
            let base = input_at(0)?;
            let FilterExpr::Graphic {
                blur_sigma,
                drop_shadow: None,
            } = base
            else {
                return Err(
                    "unsupported <feDropShadow> input (chained drop shadows in one filter)"
                        .to_owned(),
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
            Ok(FilterExpr::Graphic {
                blur_sigma,
                drop_shadow: (color.a > 0).then_some(DropShadow {
                    dx,
                    dy,
                    sigma: sigma * scale,
                    color,
                }),
            })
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
                FilterExpr::Graphic {
                    blur_sigma,
                    drop_shadow,
                } => Ok(FilterExpr::Graphic {
                    blur_sigma: (blur_sigma * blur_sigma + scaled * scaled).sqrt(),
                    drop_shadow,
                }),
                FilterExpr::Shadow {
                    dx,
                    dy,
                    sigma: s,
                    color,
                    is_alpha_mask,
                } => Ok(FilterExpr::Shadow {
                    dx,
                    dy,
                    sigma: (s * s + scaled * scaled).sqrt(),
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
                    color,
                    is_alpha_mask,
                } => Ok(FilterExpr::Shadow {
                    dx: dx + tdx,
                    dy: dy + tdy,
                    sigma,
                    color,
                    is_alpha_mask,
                }),
                g @ FilterExpr::Graphic { .. } if tdx == 0.0 && tdy == 0.0 => Ok(g),
                _ => Err("unsupported <feOffset> applied directly to SourceGraphic".to_owned()),
            }
        }
        Primitive::ColorMatrix(cm) => eval_color_matrix(input_at(0)?, *cm),
        Primitive::ComponentTransfer(ct) => match input_at(0)? {
            FilterExpr::Shadow {
                dx,
                dy,
                sigma,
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
                            color,
                            ..
                        },
                    ) => Ok(FilterExpr::Shadow {
                        dx,
                        dy,
                        sigma,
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

fn eval_color_matrix(input: FilterExpr, cm: ColorMatrix) -> Result<FilterExpr, String> {
    let ColorMatrix::Matrix(m) = cm else {
        return Err(format!(
            "unsupported <feColorMatrix type=\"{}\"> in SVG <filter>",
            cm.keyword()
        ));
    };

    if is_identity_matrix(&m) {
        return Ok(input);
    }

    let FilterExpr::Shadow {
        dx,
        dy,
        sigma,
        color,
        is_alpha_mask,
    } = input
    else {
        return Err("unsupported <feColorMatrix> applied to SourceGraphic".to_owned());
    };

    // Alpha row: must not read RGB unless input is a black alpha mask, and must have 0 bias.
    let alpha_rgb_zero = m[15..18].iter().all(|v| v.abs() <= EPS);
    if (!is_alpha_mask && !alpha_rgb_zero) || m[19].abs() > EPS || !m[18].is_finite() || m[18] < 0.0
    {
        return Err("unsupported <feColorMatrix> alpha row in SVG <filter>".to_owned());
    }

    // Check Figma `hardAlpha` (`0..0 127 0`): extracts/hardens SourceAlpha to opaque black.
    if is_alpha_mask
        && [3, 4, 8, 9, 13, 14].iter().all(|&i| m[i].abs() <= EPS)
        && m[18] >= 1.0 - EPS
    {
        return Ok(FilterExpr::Shadow {
            dx,
            dy,
            sigma,
            color: ColorRgba::BLACK,
            is_alpha_mask: true,
        });
    }

    // Check RGB rows: identity RGB scaling only alpha.
    let rgb_identity = m[..15]
        .iter()
        .zip(ColorMatrix::IDENTITY[..15].iter())
        .all(|(a, b)| (a - b).abs() <= EPS);
    if rgb_identity {
        let a = ((f32::from(color.a) / 255.0) * m[18].clamp(0.0, 1.0) * 255.0).round() as u8;
        return Ok(FilterExpr::Shadow {
            dx,
            dy,
            sigma,
            color: ColorRgba { a, ..color },
            is_alpha_mask: false,
        });
    }

    let rgb_cols_zero = [0, 1, 2, 5, 6, 7, 10, 11, 12]
        .iter()
        .all(|&i| m[i].abs() <= EPS);
    if !is_alpha_mask && !rgb_cols_zero {
        return Err("unsupported <feColorMatrix> RGB transform in SVG <filter>".to_owned());
    }

    let extract_channel = |col3: f32, col4: f32| -> Result<u8, String> {
        let val = if col3.abs() <= EPS {
            col4
        } else if col4.abs() <= EPS {
            col3
        } else {
            return Err("unsupported <feColorMatrix> RGB channel mix in SVG <filter>".to_owned());
        };
        if !val.is_finite() || !(-EPS..=1.0 + EPS).contains(&val) {
            return Err("out-of-range color channel in <feColorMatrix>".to_owned());
        }
        Ok((val.clamp(0.0, 1.0) * 255.0).round() as u8)
    };

    let r = extract_channel(m[3], m[4])?;
    let g = extract_channel(m[8], m[9])?;
    let b = extract_channel(m[13], m[14])?;
    let a = ((f32::from(color.a) / 255.0) * m[18].clamp(0.0, 1.0) * 255.0).round() as u8;

    Ok(FilterExpr::Shadow {
        dx,
        dy,
        sigma,
        color: ColorRgba::rgba(r, g, b, a),
        is_alpha_mask: false,
    })
}

fn is_identity_matrix(m: &[f32; 20]) -> bool {
    m.iter()
        .zip(ColorMatrix::IDENTITY.iter())
        .all(|(a, b)| (a - b).abs() <= EPS)
}
