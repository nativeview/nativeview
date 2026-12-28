//! Flat layer & shape-record emission from parsed Lottie JSON into [`FlatAssetWriter`].

use std::collections::HashMap;

use crate::builder::{
    pack_stroke_style, BezierPath, Easing, FlatAssetWriter, LottieGradientKind, TransformTracks,
};
use crate::parser::masks::emit_mask_matte_layer;
use crate::parser::shapes::ParsedShape;
use crate::parser::tracks::{write_transform, SlotEmitCtx};
use crate::parser::{LottieParseError, ParsedLayer};
use crate::policy::{
    LOTTIE_LAYER_FLAG_HIDDEN, LOTTIE_LAYER_FLAG_MATTE_SOURCE, LOTTIE_LAYER_NULL,
    LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_SHAPE, LOTTIE_LAYER_SOLID, LOTTIE_MATTE_LUMA_INVERTED,
    LOTTIE_MATTE_NONE, LOTTIE_MAX_LAYERS, LOTTIE_NONE_INDEX, LOTTIE_SHAPE_ELLIPSE,
    LOTTIE_SHAPE_FILL, LOTTIE_SHAPE_GRADIENT_FILL, LOTTIE_SHAPE_GRADIENT_STROKE,
    LOTTIE_SHAPE_GROUP_END, LOTTIE_SHAPE_GROUP_START, LOTTIE_SHAPE_PATH, LOTTIE_SHAPE_POLYSTAR,
    LOTTIE_SHAPE_RECT, LOTTIE_SHAPE_STROKE, LOTTIE_SHAPE_TRIM,
};

pub(crate) fn emit_comp_layers(
    writer: &mut FlatAssetWriter,
    slots: &mut SlotEmitCtx<'_>,
    comp_slot: usize,
    layers: &[ParsedLayer],
    comp_map: &HashMap<String, u32>,
) -> Result<(), LottieParseError> {
    let first_layer = writer.layers.len();
    if first_layer + layers.len() > LOTTIE_MAX_LAYERS {
        return Err(LottieParseError::new(
            "Lottie asset exceeds maximum layer limit",
        ));
    }

    let mut ind_map: HashMap<i64, u32> = HashMap::with_capacity(layers.len());
    for (local_i, layer) in layers.iter().enumerate() {
        if let Some(ind) = layer.ind {
            ind_map.insert(ind, (first_layer + local_i) as u32);
        }
    }

    // Resolve matte targets up front so we can mark matte source layers cleanly.
    let mut matte_targets: Vec<(u32, u32)> = Vec::with_capacity(layers.len());
    let mut is_matte_src: Vec<bool> = layers.iter().map(|l| l.is_matte_source).collect();

    for (local_i, layer) in layers.iter().enumerate() {
        let self_idx = (first_layer + local_i) as u32;
        if layer.matte_mode >= 1 && layer.matte_mode <= LOTTIE_MATTE_LUMA_INVERTED {
            let resolved_matte = if let Some(tp) = layer.matte_parent_ind {
                ind_map.get(&tp).copied()
            } else if local_i > 0 {
                Some((first_layer + local_i - 1) as u32)
            } else {
                None
            };
            if let Some(m_idx) = resolved_matte
                && m_idx != self_idx
                && (m_idx as usize) >= first_layer
                && (m_idx as usize) < first_layer + layers.len()
            {
                matte_targets.push((layer.matte_mode, m_idx));
                is_matte_src[(m_idx as usize) - first_layer] = true;
                continue;
            }
        }
        matte_targets.push((LOTTIE_MATTE_NONE, LOTTIE_NONE_INDEX));
    }

    for (local_i, layer) in layers.iter().enumerate() {
        let parent_idx = layer
            .parent
            .and_then(|p| ind_map.get(&p).copied())
            .unwrap_or(LOTTIE_NONE_INDEX);
        let xform: TransformTracks = write_transform(writer, slots, &layer.ks);
        let sr = if layer.sr.is_finite() && layer.sr != 0.0 {
            layer.sr
        } else {
            1.0
        };
        let mut flags = if layer.hidden {
            LOTTIE_LAYER_FLAG_HIDDEN
        } else {
            0
        };
        if is_matte_src[local_i] {
            flags |= LOTTIE_LAYER_FLAG_MATTE_SOURCE;
        }
        let (matte_mode, matte_layer) = matte_targets[local_i];

        let (kind, aux0, aux1, solid_w, solid_h) = match layer.ty {
            0 => {
                if let Some(cid) = layer
                    .ref_id
                    .as_ref()
                    .and_then(|id| comp_map.get(id).copied())
                {
                    (LOTTIE_LAYER_PRECOMP, cid, 0, 0.0, 0.0)
                } else {
                    (LOTTIE_LAYER_NULL, 0, 0, 0.0, 0.0)
                }
            }
            1 => (
                LOTTIE_LAYER_SOLID,
                0,
                layer.solid_color.to_word(),
                layer.solid_w.max(0.0),
                layer.solid_h.max(0.0),
            ),
            4 => {
                let first_shape = writer.shapes.len() as u32;
                emit_parsed_shapes(writer, slots, &layer.shapes);
                let shape_count = (writer.shapes.len() as u32) - first_shape;
                (LOTTIE_LAYER_SHAPE, first_shape, shape_count, 0.0, 0.0)
            }
            _ => (LOTTIE_LAYER_NULL, 0, 0, 0.0, 0.0),
        };

        if writer
            .push_layer([
                kind,
                parent_idx,
                layer.ip.to_bits(),
                layer.op.to_bits(),
                layer.st.to_bits(),
                xform.anchor,
                xform.position,
                xform.scale,
                xform.rotation,
                xform.opacity,
                aux0,
                aux1,
                solid_w.to_bits(),
                solid_h.to_bits(),
                sr.to_bits(),
                flags,
                matte_mode,
                matte_layer,
            ])
            .is_none()
            || writer.is_overflowed()
        {
            return Err(LottieParseError::new(
                "Lottie asset exceeds maximum word or record limit",
            ));
        }
    }

    // Lower layer `masksProperties` into synthetic `MATTE_SOURCE` shape layers parented to each
    // masked layer when no explicit track matte is already set.
    for (local_i, layer) in layers.iter().enumerate() {
        if layer.masks.is_empty() {
            continue;
        }
        let owner_idx = first_layer + local_i;
        if writer.layers[owner_idx][16] != LOTTIE_MATTE_NONE {
            continue;
        }
        if writer.layers.len() >= LOTTIE_MAX_LAYERS {
            return Err(LottieParseError::new(
                "Lottie asset exceeds maximum layer limit",
            ));
        }
        let (mode, matte_idx) = emit_mask_matte_layer(
            writer,
            slots,
            owner_idx as u32,
            layer.ip,
            layer.op,
            &layer.masks,
        );
        if writer.is_overflowed() {
            return Err(LottieParseError::new(
                "Lottie asset exceeds maximum word or record limit",
            ));
        }
        if mode != LOTTIE_MATTE_NONE {
            writer.layers[owner_idx][16] = mode;
            writer.layers[owner_idx][17] = matte_idx;
        }
    }

    let total_comp_layers = (writer.layers.len() - first_layer) as u32;
    writer.comps[comp_slot] = [first_layer as u32, total_comp_layers];
    Ok(())
}

pub(crate) fn emit_parsed_shapes(
    writer: &mut FlatAssetWriter,
    slots: &mut SlotEmitCtx<'_>,
    shapes: &[ParsedShape],
) {
    for shape in shapes {
        if writer.is_overflowed() {
            return;
        }
        match shape {
            ParsedShape::Group {
                items,
                transform,
                hidden,
            } => {
                let xform = write_transform(writer, slots, transform);
                let Some(start_idx) = writer.push_shape([
                    LOTTIE_SHAPE_GROUP_START,
                    xform.anchor,
                    xform.position,
                    xform.scale,
                    xform.rotation,
                    xform.opacity,
                    LOTTIE_NONE_INDEX,
                    LOTTIE_NONE_INDEX,
                    0,
                    0,
                    0,
                    u32::from(*hidden),
                ]) else {
                    return;
                };
                emit_parsed_shapes(writer, slots, items);
                if writer.is_overflowed() {
                    return;
                }
                let child_count = (writer.shapes.len() - start_idx - 1) as u32;
                writer.shapes[start_idx][8] = child_count;
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_GROUP_END,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        0,
                        0,
                        0,
                        0,
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::Path { keyframes, hidden } => {
                let refs: Vec<(f32, &BezierPath, Easing)> = keyframes
                    .iter()
                    .map(|k| (k.time, &k.path, k.easing))
                    .collect();
                let (first, count) = writer.add_path_keyframes(&refs);
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_PATH,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        first,
                        count,
                        0,
                        u32::from(*hidden),
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::Rect {
                pos,
                size,
                radius,
                dir,
                hidden,
            } => {
                let t_p = pos.write_track_with_slot(writer, slots, 2, false);
                let t_s = size.write_track_with_slot(writer, slots, 2, false);
                let t_r = radius.write_track_with_slot(writer, slots, 1, false);
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_RECT,
                        t_p,
                        t_s,
                        t_r,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        0,
                        0,
                        *dir,
                        u32::from(*hidden),
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::Ellipse {
                pos,
                size,
                dir,
                hidden,
            } => {
                let t_p = pos.write_track_with_slot(writer, slots, 2, false);
                let t_s = size.write_track_with_slot(writer, slots, 2, false);
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_ELLIPSE,
                        t_p,
                        t_s,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        0,
                        0,
                        *dir,
                        u32::from(*hidden),
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::Polystar {
                is_star,
                pos,
                points,
                rotation,
                inner_r,
                outer_r,
                inner_round,
                outer_round,
                hidden,
            } => {
                let t_p = pos.write_track_with_slot(writer, slots, 2, false);
                let t_pt = points.write_track_with_slot(writer, slots, 1, false);
                let t_r = rotation.write_track_with_slot(writer, slots, 1, false);
                let t_ir = inner_r.write_track_with_slot(writer, slots, 1, false);
                let t_or = outer_r.write_track_with_slot(writer, slots, 1, false);
                let t_is = inner_round.write_track_with_slot(writer, slots, 1, false);
                let t_os = outer_round.write_track_with_slot(writer, slots, 1, false);
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_POLYSTAR,
                        t_p,
                        t_pt,
                        t_r,
                        t_ir,
                        t_or,
                        t_is,
                        t_os,
                        0,
                        0,
                        if *is_star { 1 } else { 2 },
                        u32::from(*hidden),
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::Fill {
                color,
                opacity,
                rule,
                hidden,
            } => {
                let t_c = color.write_track_with_slot(writer, slots, 3, true);
                let t_o = opacity.write_track_with_slot(writer, slots, 1, false);
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_FILL,
                        t_c,
                        t_o,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        0,
                        0,
                        *rule as u32,
                        u32::from(*hidden),
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::Stroke {
                color,
                opacity,
                width,
                cap,
                join,
                miter_limit,
                dashes,
                hidden,
            } => {
                let t_c = color.write_track_with_slot(writer, slots, 3, true);
                let t_o = opacity.write_track_with_slot(writer, slots, 1, false);
                let t_w = width.write_track_with_slot(writer, slots, 1, false);
                let (dash_items, dash_offset) = dashes.write(writer, slots);
                let (first_dash, dash_count) = writer.add_dashes(&dash_items);
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_STROKE,
                        t_c,
                        t_o,
                        t_w,
                        dash_offset.unwrap_or(LOTTIE_NONE_INDEX),
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        first_dash,
                        dash_count,
                        pack_stroke_style(*cap, *join, *miter_limit),
                        u32::from(*hidden),
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::GradientFill {
                kind,
                start,
                end,
                opacity,
                highlight_len,
                highlight_angle,
                stops,
                rule,
                hidden,
            } => {
                let t_s = start.write_track_with_slot(writer, slots, 2, false);
                let t_e = end.write_track_with_slot(writer, slots, 2, false);
                let t_o = opacity.write_track_with_slot(writer, slots, 1, false);
                let t_hl = highlight_len
                    .as_ref()
                    .map_or(LOTTIE_NONE_INDEX, |p| p.write_track_with_slot(writer, slots, 1, false));
                let t_ha = highlight_angle
                    .as_ref()
                    .map_or(LOTTIE_NONE_INDEX, |p| p.write_track_with_slot(writer, slots, 1, false));
                let grad_idx = stops.write(writer);
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_GRADIENT_FILL,
                        t_s,
                        t_e,
                        t_o,
                        t_hl,
                        t_ha,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        grad_idx,
                        *kind as u32,
                        *rule as u32,
                        u32::from(*hidden),
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::GradientStroke {
                kind,
                start,
                end,
                opacity,
                width,
                cap,
                join,
                miter_limit,
                dashes,
                highlight_len,
                highlight_angle,
                stops,
                hidden,
            } => {
                let t_s = start.write_track_with_slot(writer, slots, 2, false);
                let t_e = end.write_track_with_slot(writer, slots, 2, false);
                let t_o = opacity.write_track_with_slot(writer, slots, 1, false);
                let t_w = width.write_track_with_slot(writer, slots, 1, false);
                let (dash_items, dash_offset) = dashes.write(writer, slots);
                let (first_dash, dash_count) = writer.add_dashes(&dash_items);
                let t_hl = highlight_len
                    .as_ref()
                    .map_or(LOTTIE_NONE_INDEX, |p| p.write_track_with_slot(writer, slots, 1, false));
                let t_ha = highlight_angle
                    .as_ref()
                    .map_or(LOTTIE_NONE_INDEX, |p| p.write_track_with_slot(writer, slots, 1, false));
                let grad_idx = stops.write(writer);
                let flags = u32::from(*hidden)
                    | (u32::from(*kind == LottieGradientKind::Radial) << 1)
                    | ((dash_count & 0xFF) << 8);
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_GRADIENT_STROKE,
                        t_s,
                        t_e,
                        t_o,
                        t_w,
                        dash_offset.unwrap_or(LOTTIE_NONE_INDEX),
                        t_hl,
                        t_ha,
                        grad_idx,
                        first_dash,
                        pack_stroke_style(*cap, *join, *miter_limit),
                        flags,
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::Trim {
                start,
                end,
                offset,
                mode,
                hidden,
            } => {
                let t_s = start.write_track_with_slot(writer, slots, 1, false);
                let t_e = end.write_track_with_slot(writer, slots, 1, false);
                let t_o = offset.write_track_with_slot(writer, slots, 1, false);
                if writer
                    .push_shape([
                        LOTTIE_SHAPE_TRIM,
                        t_s,
                        t_e,
                        t_o,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        LOTTIE_NONE_INDEX,
                        0,
                        0,
                        *mode as u32,
                        u32::from(*hidden),
                    ])
                    .is_none()
                {
                    return;
                }
            }
            ParsedShape::GroupTransform(_) => {}
        }
    }
}
