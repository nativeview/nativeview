//! Flat shape-record emission from parsed Lottie JSON shapes into [`FlatAssetWriter`].

use crate::builder::{pack_stroke_style, BezierPath, Easing, FlatAssetWriter};
use crate::parser::shapes::ParsedShape;
use crate::parser::tracks::write_transform;
use crate::policy::{
    LOTTIE_NONE_INDEX, LOTTIE_SHAPE_ELLIPSE, LOTTIE_SHAPE_FILL, LOTTIE_SHAPE_GROUP_END,
    LOTTIE_SHAPE_GROUP_START, LOTTIE_SHAPE_PATH, LOTTIE_SHAPE_POLYSTAR, LOTTIE_SHAPE_RECT,
    LOTTIE_SHAPE_STROKE, LOTTIE_SHAPE_TRIM,
};

pub(crate) fn emit_parsed_shapes(writer: &mut FlatAssetWriter, shapes: &[ParsedShape]) {
    for shape in shapes {
        match shape {
            ParsedShape::Group {
                items,
                transform,
                hidden,
            } => {
                let xform = write_transform(writer, transform);
                let start_idx = writer.shapes.len();
                writer.shapes.push([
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
                ]);
                emit_parsed_shapes(writer, items);
                let child_count = (writer.shapes.len() - start_idx - 1) as u32;
                writer.shapes[start_idx][8] = child_count;
                writer.shapes.push([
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
                ]);
            }
            ParsedShape::Path { keyframes, hidden } => {
                let refs: Vec<(f32, &BezierPath, Easing)> = keyframes
                    .iter()
                    .map(|k| (k.time, &k.path, k.easing))
                    .collect();
                let (first, count) = writer.add_path_keyframes(&refs);
                writer.shapes.push([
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
                ]);
            }
            ParsedShape::Rect {
                pos,
                size,
                radius,
                dir,
                hidden,
            } => {
                let t_p = pos.write_track(writer, 2);
                let t_s = size.write_track(writer, 2);
                let t_r = radius.write_track(writer, 1);
                writer.shapes.push([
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
                ]);
            }
            ParsedShape::Ellipse {
                pos,
                size,
                dir,
                hidden,
            } => {
                let t_p = pos.write_track(writer, 2);
                let t_s = size.write_track(writer, 2);
                writer.shapes.push([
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
                ]);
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
                let t_p = pos.write_track(writer, 2);
                let t_pt = points.write_track(writer, 1);
                let t_r = rotation.write_track(writer, 1);
                let t_ir = inner_r.write_track(writer, 1);
                let t_or = outer_r.write_track(writer, 1);
                let t_is = inner_round.write_track(writer, 1);
                let t_os = outer_round.write_track(writer, 1);
                writer.shapes.push([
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
                ]);
            }
            ParsedShape::Fill {
                color,
                opacity,
                rule,
                hidden,
            } => {
                let t_c = color.write_track(writer, 3);
                let t_o = opacity.write_track(writer, 1);
                writer.shapes.push([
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
                ]);
            }
            ParsedShape::Stroke {
                color,
                opacity,
                width,
                cap,
                join,
                miter_limit,
                hidden,
            } => {
                let t_c = color.write_track(writer, 3);
                let t_o = opacity.write_track(writer, 1);
                let t_w = width.write_track(writer, 1);
                writer.shapes.push([
                    LOTTIE_SHAPE_STROKE,
                    t_c,
                    t_o,
                    t_w,
                    LOTTIE_NONE_INDEX,
                    LOTTIE_NONE_INDEX,
                    LOTTIE_NONE_INDEX,
                    LOTTIE_NONE_INDEX,
                    0,
                    0,
                    pack_stroke_style(*cap, *join, *miter_limit),
                    u32::from(*hidden),
                ]);
            }
            ParsedShape::Trim {
                start,
                end,
                offset,
                mode,
                hidden,
            } => {
                let t_s = start.write_track(writer, 1);
                let t_e = end.write_track(writer, 1);
                let t_o = offset.write_track(writer, 1);
                writer.shapes.push([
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
                ]);
            }
            ParsedShape::GroupTransform(_) => {}
        }
    }
}
