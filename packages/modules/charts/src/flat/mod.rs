//! Flat word-stream `FlatResource` encoder, validator, and view for [`ChartSpec`], matching
//! [`crate::CHART_SPEC_CODEC_DESC`] word-for-word.

use nativeview_abi::{xxh64_words, Key64, Xxh64Hasher};
use nativeview_codec::{
    for_each_padded_le_word, FloatConstraint, read_flat_op_str_words, write_flat_op_str_words,
};
use nativeview_store::{FlatResource, ValidatedWords};

use crate::axes::{AxisFormat, AxisScale};
use crate::desc::{
    AXIS_CENTER_LABEL, AXIS_CENTER_METRIC, AXIS_X, AXIS_X_TITLE, AXIS_Y, AXIS_Y2, AXIS_Y2_TITLE,
    AXIS_Y_TITLE, CHART_FLAG_HAS_Y2_MAX, CHART_FLAG_HAS_Y2_MIN, CHART_FLAG_HAS_Y_MAX,
    CHART_FLAG_HAS_Y_MIN, CHART_FLAG_HORIZONTAL, CHART_FLAG_SHOW_AXES, CHART_FLAG_SHOW_BAR_LABELS,
    CHART_FLAG_SHOW_CROSSHAIR, CHART_FLAG_SHOW_GRID, CHART_FLAG_SHOW_LEGEND, ChartKind,
    ChartSeriesKind, ChartYAxis, MAX_AXIS_LABELS, MAX_CHART_LABEL_BYTES, MAX_CHART_OPS,
    MAX_CHART_SERIES, MAX_HEATMAP_DIM, MAX_HEATMAP_LABEL_BYTES, MAX_PIE_INNER_RADIUS,
    MAX_PIE_PADDING_ANGLE, MAX_TREEMAP_GROUPS, OP_AXIS_LABEL, OP_DATA_POINT, OP_HEATMAP_CELL,
    OP_PIE_CONFIG, OP_POINT_COLOR, OP_REFERENCE_LINE, OP_SECONDARY_AXIS, OP_SERIES_META,
    OP_TREEMAP_GROUP, OP_TREEMAP_TILE, REF_LINE_FLAG_DASHED, SERIES_FLAG_AREA_FILL,
    SERIES_FLAG_DASHED, SERIES_FLAG_KIND_MASK, SERIES_FLAG_KIND_SHIFT, SERIES_FLAG_SECONDARY_AXIS,
    SERIES_FLAG_SMOOTH, TILE_FLAG_HATCHED,
};
use crate::model::{
    ChartHeatmapCell, ChartPoint, ChartReferenceLine, ChartSeries, ChartSpec, ChartTreemapGroup,
    ChartTreemapItem,
};
use crate::palette::ChartColorSlot;
use crate::treemap::TreemapWeighting;

mod validate;

/// Header length in `u32` words: `op_count` + 9 header scalars.
pub(crate) const HEADER_WORDS: usize = 10;

/// Zero-copy validated view over a flat `ChartSpec` resource in `NodeStore`.
#[derive(Clone, Copy)]
pub struct ChartSpecView<'a> {
    words: &'a [u32],
}

impl<'a> ChartSpecView<'a> {
    /// Deterministic 64-bit `XXH64` content hash of the encoded chart payload.
    #[inline]
    pub fn content_hash(&self) -> u64 {
        u64::from(self.words[1]) | (u64::from(self.words[2]) << 32)
    }

    /// Number of flat op records following the header.
    #[inline]
    pub fn op_count(&self) -> u32 { self.words[0] }

    /// Chart visualization kind decoded from header word 3.
    #[inline]
    pub fn kind(&self) -> ChartKind { ChartKind::try_from_u32(self.words[3]).unwrap_or(ChartKind::Bar) }

    /// Raw `CHART_FLAG_*` header bitmask.
    #[inline]
    pub fn flags(&self) -> u32 { self.words[4] }

    /// Primary value-axis numeric scale (`Linear` or `Log10`).
    #[inline]
    pub fn y_scale(&self) -> AxisScale { AxisScale::try_from_u32(self.words[5]).unwrap_or(AxisScale::Linear) }

    /// Primary value-axis tick label formatter.
    #[inline]
    pub fn y_format(&self) -> AxisFormat { AxisFormat::try_from_u32(self.words[6]).unwrap_or(AxisFormat::Auto) }

    /// Treemap area weighting strategy.
    #[inline]
    pub fn weighting(&self) -> TreemapWeighting { TreemapWeighting::try_from_u32(self.words[7]).unwrap_or(TreemapWeighting::Sqrt) }

    /// Explicit lower primary Y-axis bound, if `CHART_FLAG_HAS_Y_MIN` is set.
    #[inline]
    pub fn y_min(&self) -> Option<f32> {
        (self.flags() & CHART_FLAG_HAS_Y_MIN != 0).then(|| f32::from_bits(self.words[8]))
    }

    /// Explicit upper primary Y-axis bound, if `CHART_FLAG_HAS_Y_MAX` is set.
    #[inline]
    pub fn y_max(&self) -> Option<f32> {
        (self.flags() & CHART_FLAG_HAS_Y_MAX != 0).then(|| f32::from_bits(self.words[9]))
    }

    /// Materializes a structured [`ChartSpec`] from the validated flat word stream.
    pub fn to_owned(&self) -> ChartSpec {
        let flags = self.flags();
        let kind = self.kind();
        let mut spec = ChartSpec {
            kind,
            horizontal: flags & CHART_FLAG_HORIZONTAL != 0,
            show_grid: flags & CHART_FLAG_SHOW_GRID != 0,
            show_axes: flags & CHART_FLAG_SHOW_AXES != 0,
            show_legend: flags & CHART_FLAG_SHOW_LEGEND != 0,
            show_bar_labels: flags & CHART_FLAG_SHOW_BAR_LABELS != 0,
            show_crosshair: flags & CHART_FLAG_SHOW_CROSSHAIR != 0,
            y_scale: self.y_scale(),
            y_format: self.y_format(),
            y2_scale: AxisScale::Linear,
            y2_format: AxisFormat::Auto,
            weighting: self.weighting(),
            y_min: self.y_min(),
            y_max: self.y_max(),
            y2_min: None,
            y2_max: None,
            inner_radius_ratio: if kind == ChartKind::Donut { 0.58 } else { 0.0 },
            padding_angle: if kind == ChartKind::Donut { 2.0 } else { 0.0 },
            center_metric: String::new(),
            center_label: String::new(),
            x_title: String::new(),
            y_title: String::new(),
            y2_title: String::new(),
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
                    let Ok(label) = read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES) else { break };
                    match axis {
                        AXIS_X => set_indexed(&mut spec.x_labels, idx, label),
                        AXIS_Y => set_indexed(&mut spec.y_labels, idx, label),
                        AXIS_X_TITLE => spec.x_title = label,
                        AXIS_Y_TITLE => spec.y_title = label,
                        AXIS_Y2_TITLE => spec.y2_title = label,
                        AXIS_CENTER_METRIC => spec.center_metric = label,
                        AXIS_CENTER_LABEL => spec.center_label = label,
                        _ => {}
                    }
                }
                OP_SERIES_META => {
                    let s_idx = self.words[pos] as usize;
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 1] as u8);
                    let s_flags = self.words[pos + 2];
                    pos += 3;
                    let Ok(name) = read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES) else { break };
                    ensure_series(&mut spec.series, s_idx);
                    if let Some(s) = spec.series.get_mut(s_idx) {
                        s.name = name;
                        s.color_slot = color_slot;
                        s.area_fill = s_flags & SERIES_FLAG_AREA_FILL != 0;
                        s.dashed = s_flags & SERIES_FLAG_DASHED != 0;
                        s.smooth = s_flags & SERIES_FLAG_SMOOTH != 0;
                        s.y_axis = if s_flags & SERIES_FLAG_SECONDARY_AXIS != 0 { ChartYAxis::Right } else { ChartYAxis::Left };
                        let raw_kind = (s_flags & SERIES_FLAG_KIND_MASK) >> SERIES_FLAG_KIND_SHIFT;
                        s.kind = ChartSeriesKind::try_from_u32(raw_kind).unwrap_or(ChartSeriesKind::Inherit);
                    }
                }
                OP_DATA_POINT => {
                    let s_idx = self.words[pos] as usize;
                    let x = f32::from_bits(self.words[pos + 1]);
                    let y = f32::from_bits(self.words[pos + 2]);
                    pos += 3;
                    let Ok(label) = read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES) else { break };
                    ensure_series(&mut spec.series, s_idx);
                    if let Some(s) = spec.series.get_mut(s_idx) {
                        s.points.push(ChartPoint { x, y, label, color_slot: None });
                    }
                }
                OP_REFERENCE_LINE => {
                    let axis = self.words[pos];
                    let value = f32::from_bits(self.words[pos + 1]);
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 2] as u8);
                    let r_flags = self.words[pos + 3];
                    pos += 4;
                    let Ok(label) = read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES) else { break };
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
                    let Ok(label) = read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES) else { break };
                    ensure_group(&mut spec.treemap_groups, g_idx);
                    if let Some(g) = spec.treemap_groups.get_mut(g_idx) {
                        g.label = label;
                        g.color_slot = color_slot;
                    }
                }
                OP_TREEMAP_TILE => {
                    let g_idx = self.words[pos] as usize;
                    let weight = f32::from_bits(self.words[pos + 1]);
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 2] as u8);
                    let t_flags = self.words[pos + 3];
                    pos += 4;
                    let Ok(label) = read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES) else { break };
                    let Ok(detail) = read_flat_op_str_words(self.words, &mut pos, MAX_CHART_LABEL_BYTES) else { break };
                    ensure_group(&mut spec.treemap_groups, g_idx);
                    if let Some(g) = spec.treemap_groups.get_mut(g_idx) {
                        g.items.push(ChartTreemapItem { label, detail, weight, color_slot, hatched: t_flags & TILE_FLAG_HATCHED != 0 });
                    }
                }
                OP_HEATMAP_CELL => {
                    let row = self.words[pos];
                    let col = self.words[pos + 1];
                    let value = f32::from_bits(self.words[pos + 2]);
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 3] as u8);
                    pos += 5;
                    let Ok(label) = read_flat_op_str_words(self.words, &mut pos, MAX_HEATMAP_LABEL_BYTES) else { break };
                    spec.heatmap_cells.push(ChartHeatmapCell { row, col, value, color_slot, label });
                }
                OP_SECONDARY_AXIS => {
                    spec.y2_scale = AxisScale::try_from_u32(self.words[pos]).unwrap_or(AxisScale::Linear);
                    spec.y2_format = AxisFormat::try_from_u32(self.words[pos + 1]).unwrap_or(AxisFormat::Auto);
                    spec.y2_min = (flags & CHART_FLAG_HAS_Y2_MIN != 0).then(|| f32::from_bits(self.words[pos + 2]));
                    spec.y2_max = (flags & CHART_FLAG_HAS_Y2_MAX != 0).then(|| f32::from_bits(self.words[pos + 3]));
                    pos += 4;
                }
                OP_PIE_CONFIG => {
                    spec.inner_radius_ratio = f32::from_bits(self.words[pos]);
                    spec.padding_angle = f32::from_bits(self.words[pos + 1]);
                    pos += 2;
                }
                OP_POINT_COLOR => {
                    let s_idx = self.words[pos] as usize;
                    let p_idx = self.words[pos + 1] as usize;
                    let color_slot = ChartColorSlot::from_u8(self.words[pos + 2] as u8);
                    pos += 3;
                    if let Some(pt) = spec.series.get_mut(s_idx).and_then(|s| s.points.get_mut(p_idx)) {
                        pt.color_slot = Some(color_slot);
                    }
                }
                _ => break,
            }
        }
        spec
    }
}

fn set_indexed(vec: &mut Vec<String>, idx: usize, value: String) {
    if idx >= MAX_AXIS_LABELS { return; }
    if vec.len() <= idx { vec.resize_with(idx + 1, String::new); }
    if let Some(slot) = vec.get_mut(idx) { *slot = value; }
}

fn ensure_series(series: &mut Vec<ChartSeries>, idx: usize) {
    if idx >= MAX_CHART_SERIES { return; }
    while series.len() <= idx {
        let i = series.len();
        series.push(ChartSeries::new(String::new(), ChartColorSlot::series(i)));
    }
}

fn ensure_group(groups: &mut Vec<ChartTreemapGroup>, idx: usize) {
    if idx >= MAX_TREEMAP_GROUPS { return; }
    while groups.len() <= idx {
        let i = groups.len();
        groups.push(ChartTreemapGroup::new(String::new(), ChartColorSlot::series(i)));
    }
}

trait PayloadSink {
    const STRICT: bool;
    fn push_words(&mut self, words: &[u32]);
    fn push_str(&mut self, text: &str, max_bytes: u32) -> bool;
}

struct VecSink<'a>(&'a mut Vec<u32>);

impl PayloadSink for VecSink<'_> {
    const STRICT: bool = true;
    #[inline]
    fn push_words(&mut self, words: &[u32]) { self.0.extend_from_slice(words); }
    #[inline]
    fn push_str(&mut self, text: &str, max_bytes: u32) -> bool {
        write_flat_op_str_words(self.0, text, max_bytes)
    }
}

struct HashSink(Xxh64Hasher);

impl PayloadSink for HashSink {
    const STRICT: bool = false;
    #[inline]
    fn push_words(&mut self, words: &[u32]) {
        for &w in words { self.0.update_u32(w); }
    }
    #[inline]
    fn push_str(&mut self, text: &str, _max_bytes: u32) -> bool {
        self.0.update_u32(text.len() as u32);
        for_each_padded_le_word(text.as_bytes(), |w| self.0.update_u32(w));
        true
    }
}

impl ChartSpec {
    fn stream_payload<S: PayloadSink>(&self, sink: &mut S) -> Option<usize> {
        let y_min = self.y_min.unwrap_or(0.0);
        let y_max = self.y_max.unwrap_or(0.0);
        let y2_min = self.y2_min.unwrap_or(0.0);
        let y2_max = self.y2_max.unwrap_or(0.0);
        if S::STRICT
            && (!FloatConstraint::Finite.check(y_min)
                || !FloatConstraint::Finite.check(y_max)
                || !FloatConstraint::Finite.check(y2_min)
                || !FloatConstraint::Finite.check(y2_max)
                || !FloatConstraint::NonNegative.check(self.inner_radius_ratio)
                || self.inner_radius_ratio > MAX_PIE_INNER_RADIUS
                || !FloatConstraint::NonNegative.check(self.padding_angle)
                || self.padding_angle > MAX_PIE_PADDING_ANGLE
                || self.series.len() > MAX_CHART_SERIES
                || self.treemap_groups.len() > MAX_TREEMAP_GROUPS
                || self.x_labels.len() > MAX_AXIS_LABELS
                || self.y_labels.len() > MAX_AXIS_LABELS)
        {
            return None;
        }
        sink.push_words(&[
            self.kind as u32,
            self.header_flags(),
            self.y_scale as u32,
            self.y_format as u32,
            self.weighting as u32,
            y_min.to_bits(),
            y_max.to_bits(),
        ]);

        let mut op_count = 0usize;
        let mut push_axis = |axis: u32, idx: u32, text: &str, sink: &mut S| -> bool {
            op_count += 1;
            sink.push_words(&[OP_AXIS_LABEL, axis, idx]);
            sink.push_str(text, MAX_CHART_LABEL_BYTES)
        };

        if !self.x_title.is_empty() && !push_axis(AXIS_X_TITLE, 0, &self.x_title, sink) { return None; }
        if !self.y_title.is_empty() && !push_axis(AXIS_Y_TITLE, 0, &self.y_title, sink) { return None; }
        if !self.y2_title.is_empty() && !push_axis(AXIS_Y2_TITLE, 0, &self.y2_title, sink) { return None; }
        if !self.center_metric.is_empty() && !push_axis(AXIS_CENTER_METRIC, 0, &self.center_metric, sink) { return None; }
        if !self.center_label.is_empty() && !push_axis(AXIS_CENTER_LABEL, 0, &self.center_label, sink) { return None; }
        for (i, lbl) in self.x_labels.iter().enumerate() {
            if !push_axis(AXIS_X, i as u32, lbl, sink) { return None; }
        }
        for (i, lbl) in self.y_labels.iter().enumerate() {
            if !push_axis(AXIS_Y, i as u32, lbl, sink) { return None; }
        }
        if self.has_secondary_y_axis() || self.y2_scale != AxisScale::Linear || self.y2_format != AxisFormat::Auto {
            op_count += 1;
            sink.push_words(&[OP_SECONDARY_AXIS, self.y2_scale as u32, self.y2_format as u32, y2_min.to_bits(), y2_max.to_bits()]);
        }
        if self.kind.is_polar() || self.inner_radius_ratio != 0.0 || self.padding_angle != 0.0 {
            op_count += 1;
            sink.push_words(&[OP_PIE_CONFIG, self.inner_radius_ratio.to_bits(), self.padding_angle.to_bits()]);
        }
        for (si, s) in self.series.iter().enumerate() {
            let mut sf = 0u32;
            if s.area_fill { sf |= SERIES_FLAG_AREA_FILL; }
            if s.dashed { sf |= SERIES_FLAG_DASHED; }
            if s.smooth { sf |= SERIES_FLAG_SMOOTH; }
            if s.y_axis == ChartYAxis::Right { sf |= SERIES_FLAG_SECONDARY_AXIS; }
            sf |= ((s.kind as u32) << SERIES_FLAG_KIND_SHIFT) & SERIES_FLAG_KIND_MASK;
            op_count += 1;
            sink.push_words(&[OP_SERIES_META, si as u32, s.color_slot as u32, sf]);
            if !sink.push_str(&s.name, MAX_CHART_LABEL_BYTES) { return None; }
            for (pi, pt) in s.points.iter().enumerate() {
                if S::STRICT && (!FloatConstraint::Finite.check(pt.x) || !FloatConstraint::Finite.check(pt.y)) { return None; }
                op_count += 1;
                sink.push_words(&[OP_DATA_POINT, si as u32, pt.x.to_bits(), pt.y.to_bits()]);
                if !sink.push_str(&pt.label, MAX_CHART_LABEL_BYTES) { return None; }
                if let Some(override_slot) = pt.color_slot {
                    op_count += 1;
                    sink.push_words(&[OP_POINT_COLOR, si as u32, pi as u32, override_slot as u32]);
                }
            }
        }
        for r in &self.reference_lines {
            if S::STRICT && ((r.axis != AXIS_X && r.axis != AXIS_Y && r.axis != AXIS_Y2) || !FloatConstraint::Finite.check(r.value)) {
                return None;
            }
            op_count += 1;
            let rf = if r.dashed { REF_LINE_FLAG_DASHED } else { 0 };
            sink.push_words(&[OP_REFERENCE_LINE, r.axis, r.value.to_bits(), r.color_slot as u32, rf]);
            if !sink.push_str(&r.label, MAX_CHART_LABEL_BYTES) { return None; }
        }
        for (gi, g) in self.treemap_groups.iter().enumerate() {
            op_count += 1;
            sink.push_words(&[OP_TREEMAP_GROUP, gi as u32, g.color_slot as u32, 0]);
            if !sink.push_str(&g.label, MAX_CHART_LABEL_BYTES) { return None; }
            for item in &g.items {
                if S::STRICT && !FloatConstraint::NonNegative.check(item.weight) { return None; }
                op_count += 1;
                let tf = if item.hatched { TILE_FLAG_HATCHED } else { 0 };
                sink.push_words(&[OP_TREEMAP_TILE, gi as u32, item.weight.to_bits(), item.color_slot as u32, tf]);
                if !sink.push_str(&item.label, MAX_CHART_LABEL_BYTES) || !sink.push_str(&item.detail, MAX_CHART_LABEL_BYTES) { return None; }
            }
        }
        for c in &self.heatmap_cells {
            if S::STRICT && (c.row >= MAX_HEATMAP_DIM || c.col >= MAX_HEATMAP_DIM || !FloatConstraint::Finite.check(c.value)) { return None; }
            op_count += 1;
            sink.push_words(&[OP_HEATMAP_CELL, c.row, c.col, c.value.to_bits(), c.color_slot as u32, 0]);
            if !sink.push_str(&c.label, MAX_HEATMAP_LABEL_BYTES) { return None; }
        }
        if S::STRICT && op_count > MAX_CHART_OPS { return None; }
        Some(op_count)
    }

    /// Deterministic XXH64 content hash matching [`ChartSpecView::content_hash`] with zero heap allocations.
    pub fn content_hash(&self) -> u64 {
        let mut sink = HashSink(Xxh64Hasher::new(0));
        let _ = self.stream_payload(&mut sink);
        sink.0.digest()
    }

    /// Clears `out` and encodes this spec reusing its existing heap capacity.
    pub fn write_words_reuse(&self, out: &mut Vec<u32>) -> bool {
        out.clear();
        self.write_words(out)
    }
}

impl FlatResource for ChartSpec {
    const KIND: Key64 = Key64::of("nv.res.chart_spec");
    type View<'a> = ChartSpecView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        out.extend_from_slice(&[0, 0, 0]);
        let mut sink = VecSink(out);
        let Some(op_count) = self.stream_payload(&mut sink) else {
            out.truncate(start);
            return false;
        };
        out[start] = op_count as u32;
        let hash = xxh64_words(&out[start + 3..], 0);
        out[start + 1] = hash as u32;
        out[start + 2] = (hash >> 32) as u32;
        true
    }

    fn validate(words: &[u32]) -> bool {
        validate::validate_chart_spec_words(words)
    }

    fn view(words: ValidatedWords<'_, Self>) -> Self::View<'_> {
        ChartSpecView { words: words.as_slice() }
    }
}
