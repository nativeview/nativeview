//! Flat word-stream `FlatResource` encoder, validator, and view for [`ChartSpec`], matching
//! [`crate::CHART_SPEC_CODEC_DESC`] word-for-word.

use nve_abi::{Key64, Xxh64Hasher};
use nve_codec::{
    FloatConstraint, read_flat_op_str_words, validate_flat_op_str_words, write_flat_op_str_words,
};
use nve_store::{FlatResource, ValidatedWords};

use crate::axes::{AxisFormat, AxisScale};
use crate::desc::{
    ALL_CHART_FLAGS, AXIS_X, AXIS_X_TITLE, AXIS_Y, AXIS_Y_TITLE, CHART_FLAG_HAS_Y_MAX,
    CHART_FLAG_HAS_Y_MIN, CHART_FLAG_HORIZONTAL, CHART_FLAG_SHOW_AXES, CHART_FLAG_SHOW_GRID,
    CHART_FLAG_SHOW_LEGEND, ChartKind, MAX_CHART_LABEL_BYTES, MAX_CHART_OPS,
    MAX_HEATMAP_LABEL_BYTES, OP_AXIS_LABEL, OP_DATA_POINT, OP_HEATMAP_CELL, OP_REFERENCE_LINE,
    OP_SERIES_META, OP_TREEMAP_GROUP, OP_TREEMAP_TILE, REF_LINE_FLAG_DASHED, SERIES_FLAG_AREA_FILL,
    SERIES_FLAG_DASHED, TILE_FLAG_HATCHED,
};
use crate::palette::ChartColorSlot;
use crate::chart_spec::{
    ChartHeatmapCell, ChartPoint, ChartReferenceLine, ChartSeries, ChartSpec, ChartTreemapGroup,
    ChartTreemapItem,
};
use crate::treemap::TreemapWeighting;

/// Header length in `u32` words: `op_count` + 9 header scalars.
const HEADER_WORDS: usize = 10;

fn hash_payload_words(words: &[u32]) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    for &w in words {
        h.update_u32(w);
    }
    h.digest()
}

/// Zero-copy validated view over a flat `ChartSpec` resource in `NodeStore`.
#[derive(Clone, Copy)]
pub struct ChartSpecView<'a> {
    words: &'a [u32],
}

impl<'a> ChartSpecView<'a> {
    #[inline]
    pub fn content_hash(&self) -> u64 {
        u64::from(self.words[1]) | (u64::from(self.words[2]) << 32)
    }

    #[inline]
    pub fn op_count(&self) -> u32 {
        self.words[0]
    }

    #[inline]
    pub fn kind(&self) -> ChartKind {
        ChartKind::from_u8(self.words[3] as u8)
    }

    #[inline]
    pub fn flags(&self) -> u32 {
        self.words[4]
    }

    #[inline]
    pub fn y_scale(&self) -> AxisScale {
        AxisScale::from_u8(self.words[5] as u8)
    }

    #[inline]
    pub fn y_format(&self) -> AxisFormat {
        AxisFormat::from_u8(self.words[6] as u8)
    }

    #[inline]
    pub fn weighting(&self) -> TreemapWeighting {
        TreemapWeighting::from_u8(self.words[7] as u8)
    }

    #[inline]
    pub fn y_min(&self) -> Option<f32> {
        (self.flags() & CHART_FLAG_HAS_Y_MIN != 0).then(|| f32::from_bits(self.words[8]))
    }

    #[inline]
    pub fn y_max(&self) -> Option<f32> {
        (self.flags() & CHART_FLAG_HAS_Y_MAX != 0).then(|| f32::from_bits(self.words[9]))
    }

    /// Materializes a structured [`ChartSpec`] from the validated flat word stream.
    pub fn to_owned(&self) -> ChartSpec {
        let flags = self.flags();
        let mut spec = ChartSpec {
            kind: self.kind(),
            horizontal: flags & CHART_FLAG_HORIZONTAL != 0,
            show_grid: flags & CHART_FLAG_SHOW_GRID != 0,
            show_axes: flags & CHART_FLAG_SHOW_AXES != 0,
            show_legend: flags & CHART_FLAG_SHOW_LEGEND != 0,
            y_scale: self.y_scale(),
            y_format: self.y_format(),
            weighting: self.weighting(),
            y_min: self.y_min(),
            y_max: self.y_max(),
            x_title: String::new(),
            y_title: String::new(),
            x_labels: Vec::new(),
            y_labels: Vec::new(),
            series: Vec::new(),
            reference_lines: Vec::new(),
            treemap_groups: Vec::new(),
            heatmap_cells: Vec::new(),
        };

        let mut pos = HEADER_WORDS;
        for _ in 0..self.op_count() {
            let opcode = self.words[pos];
            pos += 1;
            match opcode {
                OP_AXIS_LABEL => {
                    let axis = self.words[pos];
                    let idx = self.words[pos + 1] as usize;
                    pos += 2;
                    let Ok(label) =
                        read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES)
                    else {
                        break;
                    };
                    match axis {
                        AXIS_X => set_indexed(&mut spec.x_labels, idx, label),
                        AXIS_Y => set_indexed(&mut spec.y_labels, idx, label),
                        AXIS_X_TITLE => spec.x_title = label,
                        AXIS_Y_TITLE => spec.y_title = label,
                        _ => {}
                    }
                }
                OP_SERIES_META => {
                    let s_idx = self.words[pos] as usize;
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 1] as u8);
                    let s_flags = self.words[pos + 2];
                    pos += 3;
                    let Ok(name) =
                        read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES)
                    else {
                        break;
                    };
                    ensure_series(&mut spec.series, s_idx);
                    let s = &mut spec.series[s_idx];
                    s.name = name;
                    s.color_slot = color_slot;
                    s.area_fill = s_flags & SERIES_FLAG_AREA_FILL != 0;
                    s.dashed = s_flags & SERIES_FLAG_DASHED != 0;
                }
                OP_DATA_POINT => {
                    let s_idx = self.words[pos] as usize;
                    let x = f32::from_bits(self.words[pos + 1]);
                    let y = f32::from_bits(self.words[pos + 2]);
                    pos += 3;
                    let Ok(label) =
                        read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES)
                    else {
                        break;
                    };
                    ensure_series(&mut spec.series, s_idx);
                    spec.series[s_idx].points.push(ChartPoint { x, y, label });
                }
                OP_REFERENCE_LINE => {
                    let axis = self.words[pos];
                    let value = f32::from_bits(self.words[pos + 1]);
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 2] as u8);
                    let r_flags = self.words[pos + 3];
                    pos += 4;
                    let Ok(label) =
                        read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES)
                    else {
                        break;
                    };
                    spec.reference_lines.push(ChartReferenceLine {
                        axis,
                        value,
                        color_slot,
                        dashed: r_flags & REF_LINE_FLAG_DASHED != 0,
                        label,
                    });
                }
                OP_TREEMAP_GROUP => {
                    let g_idx = self.words[pos] as usize;
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 1] as u8);
                    pos += 3;
                    let Ok(label) =
                        read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES)
                    else {
                        break;
                    };
                    ensure_group(&mut spec.treemap_groups, g_idx);
                    spec.treemap_groups[g_idx].label = label;
                    spec.treemap_groups[g_idx].color_slot = color_slot;
                }
                OP_TREEMAP_TILE => {
                    let g_idx = self.words[pos] as usize;
                    let weight = f32::from_bits(self.words[pos + 1]);
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 2] as u8);
                    let t_flags = self.words[pos + 3];
                    pos += 4;
                    let Ok(label) =
                        read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES)
                    else {
                        break;
                    };
                    let Ok(detail) =
                        read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES)
                    else {
                        break;
                    };
                    ensure_group(&mut spec.treemap_groups, g_idx);
                    spec.treemap_groups[g_idx].items.push(ChartTreemapItem {
                        label,
                        detail,
                        weight,
                        color_slot,
                        hatched: t_flags & TILE_FLAG_HATCHED != 0,
                    });
                }
                OP_HEATMAP_CELL => {
                    let row = self.words[pos];
                    let col = self.words[pos + 1];
                    let value = f32::from_bits(self.words[pos + 2]);
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 3] as u8);
                    pos += 5;
                    let Ok(label) =
                        read_flat_op_str_words(self.words, &mut pos, MAX_HEATMAP_LABEL_BYTES)
                    else {
                        break;
                    };
                    spec.heatmap_cells.push(ChartHeatmapCell {
                        row,
                        col,
                        value,
                        color_slot,
                        label,
                    });
                }
                _ => break,
            }
        }
        spec
    }
}

fn set_indexed(vec: &mut Vec<String>, idx: usize, value: String) {
    if idx >= 4096 {
        return;
    }
    if vec.len() <= idx {
        vec.resize_with(idx + 1, String::new);
    }
    vec[idx] = value;
}

fn ensure_series(series: &mut Vec<ChartSeries>, idx: usize) {
    if idx >= 256 {
        return;
    }
    while series.len() <= idx {
        let i = series.len();
        series.push(ChartSeries::new(String::new(), ChartColorSlot::series(i)));
    }
}

fn ensure_group(groups: &mut Vec<ChartTreemapGroup>, idx: usize) {
    if idx >= 256 {
        return;
    }
    while groups.len() <= idx {
        let i = groups.len();
        groups.push(ChartTreemapGroup::new(String::new(), ChartColorSlot::series(i)));
    }
}

impl FlatResource for ChartSpec {
    const KIND: Key64 = Key64::of("nve.res.chart_spec");
    type View<'a> = ChartSpecView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let y_min = self.y_min.unwrap_or(0.0);
        let y_max = self.y_max.unwrap_or(0.0);
        if !FloatConstraint::Finite.check(y_min) || !FloatConstraint::Finite.check(y_max) {
            return false;
        }
        let start = out.len();
        out.extend_from_slice(&[
            0,
            0,
            0,
            self.kind as u32,
            self.header_flags(),
            self.y_scale as u32,
            self.y_format as u32,
            self.weighting as u32,
            y_min.to_bits(),
            y_max.to_bits(),
        ]);

        let mut op_count = 0usize;
        let mut push_axis = |axis: u32, idx: u32, text: &str, out: &mut Vec<u32>| -> bool {
            op_count += 1;
            out.extend_from_slice(&[OP_AXIS_LABEL, axis, idx]);
            write_flat_op_str_words(out, text, MAX_CHART_LABEL_BYTES)
        };

        if !self.x_title.is_empty() && !push_axis(AXIS_X_TITLE, 0, &self.x_title, out) {
            return false;
        }
        if !self.y_title.is_empty() && !push_axis(AXIS_Y_TITLE, 0, &self.y_title, out) {
            return false;
        }
        for (i, lbl) in self.x_labels.iter().enumerate() {
            if !push_axis(AXIS_X, i as u32, lbl, out) { return false; }
        }
        for (i, lbl) in self.y_labels.iter().enumerate() {
            if !push_axis(AXIS_Y, i as u32, lbl, out) { return false; }
        }
        for (si, s) in self.series.iter().enumerate() {
            let mut sf = 0u32;
            if s.area_fill { sf |= SERIES_FLAG_AREA_FILL; }
            if s.dashed { sf |= SERIES_FLAG_DASHED; }
            op_count += 1;
            out.extend_from_slice(&[OP_SERIES_META, si as u32, s.color_slot as u32, sf]);
            if !write_flat_op_str_words(out, &s.name, MAX_CHART_LABEL_BYTES) { return false; }
            for pt in &s.points {
                if !FloatConstraint::Finite.check(pt.x) || !FloatConstraint::Finite.check(pt.y) {
                    return false;
                }
                op_count += 1;
                out.extend_from_slice(&[OP_DATA_POINT, si as u32, pt.x.to_bits(), pt.y.to_bits()]);
                if !write_flat_op_str_words(out, &pt.label, MAX_CHART_LABEL_BYTES) { return false; }
            }
        }
        for r in &self.reference_lines {
            if !FloatConstraint::Finite.check(r.value) { return false; }
            op_count += 1;
            let rf = if r.dashed { REF_LINE_FLAG_DASHED } else { 0 };
            out.extend_from_slice(&[OP_REFERENCE_LINE, r.axis, r.value.to_bits(), r.color_slot as u32, rf]);
            if !write_flat_op_str_words(out, &r.label, MAX_CHART_LABEL_BYTES) { return false; }
        }
        for (gi, g) in self.treemap_groups.iter().enumerate() {
            op_count += 1;
            out.extend_from_slice(&[OP_TREEMAP_GROUP, gi as u32, g.color_slot as u32, 0]);
            if !write_flat_op_str_words(out, &g.label, MAX_CHART_LABEL_BYTES) { return false; }
            for item in &g.items {
                if !FloatConstraint::NonNegative.check(item.weight) { return false; }
                op_count += 1;
                let tf = if item.hatched { TILE_FLAG_HATCHED } else { 0 };
                out.extend_from_slice(&[OP_TREEMAP_TILE, gi as u32, item.weight.to_bits(), item.color_slot as u32, tf]);
                if !write_flat_op_str_words(out, &item.label, MAX_CHART_LABEL_BYTES)
                    || !write_flat_op_str_words(out, &item.detail, MAX_CHART_LABEL_BYTES)
                {
                    return false;
                }
            }
        }
        for c in &self.heatmap_cells {
            if !FloatConstraint::Finite.check(c.value) { return false; }
            op_count += 1;
            out.extend_from_slice(&[OP_HEATMAP_CELL, c.row, c.col, c.value.to_bits(), c.color_slot as u32, 0]);
            if !write_flat_op_str_words(out, &c.label, MAX_HEATMAP_LABEL_BYTES) { return false; }
        }

        if op_count > MAX_CHART_OPS {
            return false;
        }
        out[start] = op_count as u32;
        let hash = hash_payload_words(&out[start + 3..]);
        out[start + 1] = hash as u32;
        out[start + 2] = (hash >> 32) as u32;
        true
    }

    fn validate(words: &[u32]) -> bool {
        if words.len() < HEADER_WORDS {
            return false;
        }
        let op_count = words[0] as usize;
        if op_count > MAX_CHART_OPS {
            return false;
        }
        let expected_hash = u64::from(words[1]) | (u64::from(words[2]) << 32);
        if hash_payload_words(&words[3..]) != expected_hash {
            return false;
        }
        if words[3] > u8::MAX as u32 || ChartKind::try_from_u8(words[3] as u8).is_none() {
            return false;
        }
        if words[4] & !ALL_CHART_FLAGS != 0 {
            return false;
        }
        if words[5] > u8::MAX as u32 || AxisScale::try_from_u8(words[5] as u8).is_none() {
            return false;
        }
        if words[6] > u8::MAX as u32 || AxisFormat::try_from_u8(words[6] as u8).is_none() {
            return false;
        }
        if words[7] > u8::MAX as u32 || TreemapWeighting::try_from_u8(words[7] as u8).is_none() {
            return false;
        }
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
                    if pos + 2 > words.len() { return false; }
                    pos += 2;
                    if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err() {
                        return false;
                    }
                }
                OP_SERIES_META | OP_TREEMAP_GROUP => {
                    if pos + 3 > words.len() { return false; }
                    pos += 3;
                    if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err() {
                        return false;
                    }
                }
                OP_DATA_POINT => {
                    if pos + 3 > words.len()
                        || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 1]))
                        || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 2]))
                    {
                        return false;
                    }
                    pos += 3;
                    if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err() {
                        return false;
                    }
                }
                OP_REFERENCE_LINE => {
                    if pos + 4 > words.len()
                        || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 1]))
                    {
                        return false;
                    }
                    pos += 4;
                    if validate_flat_op_str_words(words, &mut pos, MAX_CHART_LABEL_BYTES).is_err() {
                        return false;
                    }
                }
                OP_TREEMAP_TILE => {
                    if pos + 4 > words.len()
                        || !FloatConstraint::NonNegative.check(f32::from_bits(words[pos + 1]))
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
                        || !FloatConstraint::Finite.check(f32::from_bits(words[pos + 2]))
                    {
                        return false;
                    }
                    pos += 5;
                    if validate_flat_op_str_words(words, &mut pos, MAX_HEATMAP_LABEL_BYTES).is_err() {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        pos == words.len()
    }

    fn view(words: ValidatedWords<'_, Self>) -> Self::View<'_> {
        ChartSpecView { words: words.as_slice() }
    }
}
