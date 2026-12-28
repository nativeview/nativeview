//! Flat `nv.res.chart_spec` binary stream validator shared by [`super::ChartSpec`].

use nativeview_abi::xxh64_words;
use nativeview_codec::{FloatConstraint, validate_flat_op_str_words};

use crate::axes::{AxisFormat, AxisScale};
use crate::desc::{
    ALL_CHART_FLAGS, ALL_REF_LINE_FLAGS, ALL_SERIES_FLAGS, ALL_TILE_FLAGS, AXIS_CENTER_LABEL,
    AXIS_X, AXIS_Y, AXIS_Y2, ChartKind, ChartSeriesKind, MAX_AXIS_LABELS, MAX_CHART_LABEL_BYTES,
    MAX_CHART_OPS, MAX_CHART_SERIES, MAX_HEATMAP_DIM, MAX_HEATMAP_LABEL_BYTES,
    MAX_PIE_INNER_RADIUS, MAX_PIE_PADDING_ANGLE, MAX_TREEMAP_GROUPS, OP_AXIS_LABEL, OP_DATA_POINT,
    OP_HEATMAP_CELL, OP_PIE_CONFIG, OP_POINT_COLOR, OP_REFERENCE_LINE, OP_SECONDARY_AXIS,
    OP_SERIES_META, OP_TREEMAP_GROUP, OP_TREEMAP_TILE, SERIES_FLAG_KIND_MASK,
    SERIES_FLAG_KIND_SHIFT,
};
use crate::palette::ChartColorSlot;
use crate::treemap::TreemapWeighting;

use super::HEADER_WORDS;

#[inline]
fn is_valid_color_slot(word: u32) -> bool {
    word < ChartColorSlot::COUNT as u32
}

#[inline]
fn is_valid_series_flags(flags: u32) -> bool {
    if (flags & !ALL_SERIES_FLAGS) != 0 {
        return false;
    }
    let raw_kind = (flags & SERIES_FLAG_KIND_MASK) >> SERIES_FLAG_KIND_SHIFT;
    ChartSeriesKind::try_from_u32(raw_kind).is_some()
}

pub(super) fn validate_chart_spec_words(words: &[u32]) -> bool {
    if words.len() < HEADER_WORDS { return false; }
    let op_count = words[0] as usize;
    if op_count > MAX_CHART_OPS { return false; }
    let expected_hash = u64::from(words[1]) | (u64::from(words[2]) << 32);
    if xxh64_words(&words[3..], 0) != expected_hash { return false; }
    if ChartKind::try_from_u32(words[3]).is_none() { return false; }
    if words[4] & !ALL_CHART_FLAGS != 0 { return false; }
    if AxisScale::try_from_u32(words[5]).is_none() { return false; }
    if AxisFormat::try_from_u32(words[6]).is_none() { return false; }
    if TreemapWeighting::try_from_u32(words[7]).is_none() { return false; }
    if !FloatConstraint::Finite.check(f32::from_bits(words[8]))
        || !FloatConstraint::Finite.check(f32::from_bits(words[9]))
    {
        return false;
    }

    let mut pos = HEADER_WORDS;
    for _ in 0..op_count {
        if pos >= words.len() { return false; }
        let opcode = words[pos];
        pos += 1;
        match opcode {
            OP_AXIS_LABEL => {
                if pos + 2 > words.len() || words[pos] > AXIS_CENTER_LABEL || words[pos + 1] >= MAX_AXIS_LABELS as u32 {
                    return false;
                }
                pos += 2;
                if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err() { return false; }
            }
            OP_SERIES_META => {
                if pos + 3 > words.len()
                    || words[pos] >= MAX_CHART_SERIES as u32
                    || !is_valid_color_slot(words[pos + 1])
                    || !is_valid_series_flags(words[pos + 2])
                {
                    return false;
                }
                pos += 3;
                if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err() { return false; }
            }
            OP_TREEMAP_GROUP => {
                if pos + 3 > words.len()
                    || words[pos] >= MAX_TREEMAP_GROUPS as u32
                    || !is_valid_color_slot(words[pos + 1])
                    || words[pos + 2] != 0
                {
                    return false;
                }
                pos += 3;
                if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err() { return false; }
            }
            OP_DATA_POINT => {
                if pos + 3 > words.len()
                    || words[pos] >= MAX_CHART_SERIES as u32
                    || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 1]))
                    || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 2]))
                {
                    return false;
                }
                pos += 3;
                if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err() { return false; }
            }
            OP_REFERENCE_LINE => {
                if pos + 4 > words.len()
                    || (words[pos] != AXIS_X && words[pos] != AXIS_Y && words[pos] != AXIS_Y2)
                    || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 1]))
                    || !is_valid_color_slot(words[pos + 2])
                    || (words[pos + 3] & !ALL_REF_LINE_FLAGS) != 0
                {
                    return false;
                }
                pos += 4;
                if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err() { return false; }
            }
            OP_TREEMAP_TILE => {
                if pos + 4 > words.len()
                    || words[pos] >= MAX_TREEMAP_GROUPS as u32
                    || !FloatConstraint::NonNegative.check(f32::from_bits(words[pos + 1]))
                    || !is_valid_color_slot(words[pos + 2])
                    || (words[pos + 3] & !ALL_TILE_FLAGS) != 0
                {
                    return false;
                }
                pos += 4;
                if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err()
                    || validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err()
                {
                    return false;
                }
            }
            OP_HEATMAP_CELL => {
                if pos + 5 > words.len()
                    || words[pos] >= MAX_HEATMAP_DIM
                    || words[pos + 1] >= MAX_HEATMAP_DIM
                    || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 2]))
                    || !is_valid_color_slot(words[pos + 3])
                    || words[pos + 4] != 0
                {
                    return false;
                }
                pos += 5;
                if validate_flat_op_str_words(words, &mut pos, MAX_HEATMAP_LABEL_BYTES).is_err() { return false; }
            }
            OP_SECONDARY_AXIS => {
                if pos + 4 > words.len()
                    || AxisScale::try_from_u32(words[pos]).is_none()
                    || AxisFormat::try_from_u32(words[pos + 1]).is_none()
                    || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 2]))
                    || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 3]))
                {
                    return false;
                }
                pos += 4;
            }
            OP_PIE_CONFIG => {
                if pos + 2 > words.len() { return false; }
                let ir = f32::from_bits(words[pos]);
                let pa = f32::from_bits(words[pos + 1]);
                if !FloatConstraint::NonNegative.check(ir)
                    || ir > MAX_PIE_INNER_RADIUS
                    || !FloatConstraint::NonNegative.check(pa)
                    || pa > MAX_PIE_PADDING_ANGLE
                {
                    return false;
                }
                pos += 2;
            }
            OP_POINT_COLOR => {
                if pos + 3 > words.len()
                    || words[pos] >= MAX_CHART_SERIES as u32
                    || !is_valid_color_slot(words[pos + 2])
                {
                    return false;
                }
                pos += 3;
            }
            _ => return false,
        }
    }
    pos == words.len()
}
