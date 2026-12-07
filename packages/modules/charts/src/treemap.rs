//! Bruls–Huizing–van Wijk 2-level nested squarified treemap layout engine.
//!
//! Computes deterministic normalized `[0..1]×[0..1]` group + leaf rects, supporting `Raw`,
//! balanced `Sqrt`, and `Equal` weighting, group header pills, `hatched` flags, and smart
//! label-visibility thresholds so small tiles never clip or overlap.

use crate::palette::ChartColorSlot;

/// Area weighting strategy for treemap tiles.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Sqrt)]
pub enum TreemapWeighting {
    /// Proportional directly to raw tile weight.
    Raw = 0,
    /// Square-root balanced weighting keeping small tiles legible beside large outliers.
    #[default]
    Sqrt = 1,
    /// Equal area assigned to every positive-weight tile.
    Equal = 2,
}

impl TreemapWeighting {
    /// Transforms a raw non-negative weight into its effective layout area weight.
    #[inline]
    pub fn effective(self, raw: f32) -> f32 {
        if !raw.is_finite() || raw <= 0.0 {
            return 0.0;
        }
        match self {
            Self::Raw => raw,
            Self::Sqrt => raw.sqrt(),
            Self::Equal => 1.0,
        }
    }
}

/// Normalized `[0..1]×[0..1]` rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NormRect {
    /// Normalized left origin in `[0.0, 1.0]`.
    pub x: f32,
    /// Normalized top origin in `[0.0, 1.0]`.
    pub y: f32,
    /// Normalized width in `[0.0, 1.0]`.
    pub w: f32,
    /// Normalized height in `[0.0, 1.0]`.
    pub h: f32,
}

impl NormRect {
    /// Full unit square `(0, 0, 1, 1)`.
    pub const UNIT: Self = Self { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

    /// Insets this rectangle by `(dx, dy)` on all sides, clamping width and height to `>= 0`.
    #[inline]
    pub fn inset(self, dx: f32, dy: f32) -> Self {
        let nx = self.x + dx;
        let ny = self.y + dy;
        let nw = (self.w - dx * 2.0).max(0.0);
        let nh = (self.h - dy * 2.0).max(0.0);
        Self { x: nx, y: ny, w: nw, h: nh }
    }

    /// Insets by `(dx, dy)` while capping each side to at most 25% of width/height so thin tiles
    /// never collapse to zero area.
    #[inline]
    pub fn inset_bounded(self, dx: f32, dy: f32) -> Self {
        let bx = dx.min((self.w * 0.25).max(0.0));
        let by = dy.min((self.h * 0.25).max(0.0));
        self.inset(bx, by)
    }

    /// Maps this normalized rect into pixel coordinates `(ox, oy, ow, oh)`.
    #[inline]
    pub fn to_pixels(self, ox: f32, oy: f32, ow: f32, oh: f32) -> (f32, f32, f32, f32) {
        (ox + self.x * ow, oy + self.y * oh, self.w * ow, self.h * oh)
    }
}

/// One group input for [`layout_treemap`].
#[derive(Debug, Clone, Copy)]
pub struct TreemapGroupInput<'a> {
    /// 0-based group index matching [`TreemapTileInput::group_idx`].
    pub group_idx: usize,
    /// Semantic color slot for the group container and header.
    pub color_slot: ChartColorSlot,
    /// Display header label for this group.
    pub label: &'a str,
}

/// One leaf tile input for [`layout_treemap`].
#[derive(Debug, Clone, Copy)]
pub struct TreemapTileInput<'a> {
    /// Owning group index.
    pub group_idx: usize,
    /// 0-based item index within the owning group.
    pub item_idx: usize,
    /// Non-negative raw area weight.
    pub weight: f32,
    /// Semantic color slot for the tile fill.
    pub color_slot: ChartColorSlot,
    /// Whether the tile renders with diagonal hatching.
    pub hatched: bool,
    /// Primary tile label.
    pub label: &'a str,
    /// Optional secondary detail caption.
    pub detail: &'a str,
}

/// Computed layout for one treemap group container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreemapGroupLayout {
    /// Source group index.
    pub group_idx: usize,
    /// Outer normalized bounds of the group.
    pub rect: NormRect,
    /// Normalized bounds of the group's header band.
    pub header_rect: NormRect,
    /// Normalized bounds containing the group's child tiles.
    pub content_rect: NormRect,
    /// Semantic color slot for the group.
    pub color_slot: ChartColorSlot,
    /// Whether the group header band is tall/wide enough to render legibly.
    pub show_header: bool,
    /// Inclusive start index into [`TreemapLayout::tiles`].
    pub tile_start: usize,
    /// Exclusive end index into [`TreemapLayout::tiles`].
    pub tile_end: usize,
}

/// Computed layout for one leaf treemap tile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreemapTileLayout {
    /// Source group index.
    pub group_idx: usize,
    /// Source item index within its group.
    pub item_idx: usize,
    /// Normalized tile bounds within `[0..1]×[0..1]`.
    pub rect: NormRect,
    /// Semantic color slot for the tile.
    pub color_slot: ChartColorSlot,
    /// Whether diagonal hatching is enabled.
    pub hatched: bool,
    /// Whether the tile is large enough to show its primary label.
    pub show_label: bool,
    /// Whether the tile is large enough to show its secondary detail caption.
    pub show_detail: bool,
}

/// Complete 2-level nested squarified treemap layout.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreemapLayout {
    /// Laid-out top-level groups.
    pub groups: Vec<TreemapGroupLayout>,
    /// Laid-out leaf tiles grouped contiguously by `[group.tile_start..group.tile_end]`.
    pub tiles: Vec<TreemapTileLayout>,
}

/// Determines whether a tile of pixel size `(px_w, px_h)` can legibly display its title and detail.
#[inline]
pub fn tile_label_visibility(px_w: f32, px_h: f32, has_detail: bool) -> (bool, bool) {
    let show_label = px_w >= 34.0 && px_h >= 20.0;
    let show_detail = show_label && has_detail && px_w >= 68.0 && px_h >= 40.0;
    (show_label, show_detail)
}

/// Computes a header pill's `(y, height)` inside header band `(hy, hh)`, guaranteeing
/// `pill_h <= hh - 2.0` so the pill never overlaps the group's tile content area.
#[inline]
pub fn treemap_pill_vertical(hy: f32, hh: f32) -> (f32, f32) {
    let max_h = (hh - 2.0).max(1.0);
    let pill_h = (hh - 4.0).min(18.0).min(max_h).max(10.0f32.min(max_h));
    let pill_y = hy + ((hh - pill_h) * 0.5).max(0.0);
    (pill_y, pill_h)
}

/// Computes a 2-level nested Bruls–Huizing–van Wijk squarified treemap layout normalized to
/// `[0..1]×[0..1]`, using `(ref_width, ref_height)` for pixel-accurate header proportions,
/// gutters, and smart label visibility thresholds.
pub fn layout_treemap(
    groups: &[TreemapGroupInput<'_>],
    items: &[TreemapTileInput<'_>],
    weighting: TreemapWeighting,
    ref_width: f32,
    ref_height: f32,
) -> TreemapLayout {
    let w_px = if ref_width.is_finite() && ref_width > 1.0 { ref_width } else { 640.0 };
    let h_px = if ref_height.is_finite() && ref_height > 1.0 { ref_height } else { 360.0 };

    if items.is_empty() {
        return TreemapLayout::default();
    }

    // Collect effective positive weights per group.
    let mut group_entries: Vec<(usize, f32, Vec<usize>)> = Vec::with_capacity(groups.len().max(1));
    if groups.is_empty() {
        let mut idxs = Vec::new();
        let mut total = 0.0f32;
        for (i, item) in items.iter().enumerate() {
            let eff = weighting.effective(item.weight);
            if eff > 0.0 {
                total += eff;
                idxs.push(i);
            }
        }
        if total > 0.0 {
            group_entries.push((0, total, idxs));
        }
    } else {
        for (gi, g) in groups.iter().enumerate() {
            let mut idxs = Vec::new();
            let mut total = 0.0f32;
            for (ii, item) in items.iter().enumerate() {
                if item.group_idx == g.group_idx {
                    let eff = weighting.effective(item.weight);
                    if eff > 0.0 {
                        total += eff;
                        idxs.push(ii);
                    }
                }
            }
            if total > 0.0 {
                group_entries.push((gi, total, idxs));
            }
        }
    }

    if group_entries.is_empty() {
        return TreemapLayout::default();
    }

    // Sort groups descending by total effective weight (stable on group index).
    group_entries.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let group_weights: Vec<f32> = group_entries.iter().map(|e| e.1).collect();
    let group_rects = squarify_rects(&group_weights, NormRect::UNIT, w_px, h_px);

    let group_gap_x = (3.0 / w_px).min(0.02);
    let group_gap_y = (3.0 / h_px).min(0.02);
    let tile_gap_x = (1.5 / w_px).min(0.01);
    let tile_gap_y = (1.5 / h_px).min(0.01);
    let header_h_norm = (22.0 / h_px).min(0.18);

    let multi_group = group_entries.len() > 1;
    let mut out_groups = Vec::with_capacity(group_entries.len());
    let mut out_tiles = Vec::with_capacity(items.len());

    for ((gi, _, mut item_indices), raw_rect) in group_entries.into_iter().zip(group_rects) {
        let rect = if multi_group {
            raw_rect.inset_bounded(group_gap_x, group_gap_y)
        } else {
            raw_rect
        };
        let group_meta = groups.get(gi);
        let group_idx = group_meta.map_or(0, |g| g.group_idx);
        let color_slot = group_meta.map_or(ChartColorSlot::Series0, |g| g.color_slot);
        let has_label = group_meta.is_some_and(|g| !g.label.is_empty());
        let px_w = rect.w * w_px;
        let px_h = rect.h * h_px;
        let show_header = has_label && px_w >= 54.0 && px_h >= 44.0;
        let (header_rect, content_rect) = if show_header {
            let hh = header_h_norm.min(rect.h * 0.35);
            let hdr = NormRect { x: rect.x, y: rect.y, w: rect.w, h: hh };
            let body = NormRect {
                x: rect.x,
                y: rect.y + hh,
                w: rect.w,
                h: (rect.h - hh).max(0.0),
            };
            (hdr, body)
        } else {
            (NormRect::default(), rect)
        };

        // Sort items inside this group descending by effective weight.
        item_indices.sort_by(|&a, &b| {
            let wa = weighting.effective(items[a].weight);
            let wb = weighting.effective(items[b].weight);
            wb.total_cmp(&wa).then_with(|| items[a].item_idx.cmp(&items[b].item_idx))
        });

        let tile_weights: Vec<f32> = item_indices
            .iter()
            .map(|&idx| weighting.effective(items[idx].weight))
            .collect();
        let tile_rects = squarify_rects(&tile_weights, content_rect, w_px, h_px);

        let tile_start = out_tiles.len();
        for (&idx, tr) in item_indices.iter().zip(tile_rects) {
            let inset_tr = tr.inset_bounded(tile_gap_x, tile_gap_y);
            let item = &items[idx];
            let (show_label, show_detail) = tile_label_visibility(
                inset_tr.w * w_px,
                inset_tr.h * h_px,
                !item.detail.is_empty(),
            );
            out_tiles.push(TreemapTileLayout {
                group_idx: item.group_idx,
                item_idx: item.item_idx,
                rect: inset_tr,
                color_slot: item.color_slot,
                hatched: item.hatched,
                show_label,
                show_detail,
            });
        }
        let tile_end = out_tiles.len();
        out_groups.push(TreemapGroupLayout {
            group_idx,
            rect,
            header_rect,
            content_rect,
            color_slot,
            show_header,
            tile_start,
            tile_end,
        });
    }

    TreemapLayout {
        groups: out_groups,
        tiles: out_tiles,
    }
}

/// Core Bruls–Huizing–van Wijk squarified subdivision of `bounds` for descending positive `weights`,
/// evaluating aspect ratios in pixel space `(w_px, h_px)`.
fn squarify_rects(weights: &[f32], bounds: NormRect, w_px: f32, h_px: f32) -> Vec<NormRect> {
    let n = weights.len();
    let mut out = vec![NormRect::default(); n];
    if n == 0 || bounds.w <= 0.0 || bounds.h <= 0.0 {
        return out;
    }
    let total_weight: f64 = weights.iter().map(|&w| f64::from(w.max(0.0))).sum();
    if total_weight <= 0.0 {
        return out;
    }

    // Work in pixel coordinates so aspect ratios match actual visual pixels, then normalize back.
    let mut rx = f64::from(bounds.x * w_px);
    let mut ry = f64::from(bounds.y * h_px);
    let mut rw = f64::from(bounds.w * w_px);
    let mut rh = f64::from(bounds.h * h_px);
    let total_area = rw * rh;

    let areas: Vec<f64> = weights
        .iter()
        .map(|&w| (f64::from(w.max(0.0)) / total_weight) * total_area)
        .collect();

    let mut i = 0usize;
    while i < n && rw > 1e-6 && rh > 1e-6 {
        let short_side = rw.min(rh);
        let mut row_end = i + 1;
        let mut row_sum = areas[i];
        let mut best_worst = worst_aspect(&areas[i..row_end], row_sum, short_side);

        while row_end < n {
            let candidate_sum = row_sum + areas[row_end];
            let candidate_worst = worst_aspect(&areas[i..=row_end], candidate_sum, short_side);
            if candidate_worst <= best_worst {
                row_sum = candidate_sum;
                best_worst = candidate_worst;
                row_end += 1;
            } else {
                break;
            }
        }

        // Lay out row `i..row_end` along the short side.
        if rw >= rh {
            let col_w = (row_sum / rh).min(rw);
            let mut cy = ry;
            for k in i..row_end {
                let ch = if col_w > 1e-9 { (areas[k] / col_w).min(ry + rh - cy) } else { 0.0 };
                out[k] = NormRect {
                    x: (rx / f64::from(w_px)) as f32,
                    y: (cy / f64::from(h_px)) as f32,
                    w: (col_w / f64::from(w_px)) as f32,
                    h: (ch / f64::from(h_px)) as f32,
                };
                cy += ch;
            }
            rx += col_w;
            rw = (rw - col_w).max(0.0);
        } else {
            let row_h = (row_sum / rw).min(rh);
            let mut cx = rx;
            for k in i..row_end {
                let cw = if row_h > 1e-9 { (areas[k] / row_h).min(rx + rw - cx) } else { 0.0 };
                out[k] = NormRect {
                    x: (cx / f64::from(w_px)) as f32,
                    y: (ry / f64::from(h_px)) as f32,
                    w: (cw / f64::from(w_px)) as f32,
                    h: (row_h / f64::from(h_px)) as f32,
                };
                cx += cw;
            }
            ry += row_h;
            rh = (rh - row_h).max(0.0);
        }

        i = row_end;
    }

    out
}

#[inline]
fn worst_aspect(row: &[f64], sum: f64, short_side: f64) -> f64 {
    if row.is_empty() || sum <= 0.0 || short_side <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = sum * sum;
    let w2 = short_side * short_side;
    let mut min_a = f64::INFINITY;
    let mut max_a = 0.0f64;
    for &a in row {
        if a > 0.0 {
            min_a = min_a.min(a);
            max_a = max_a.max(a);
        }
    }
    if !min_a.is_finite() || min_a <= 0.0 {
        return f64::INFINITY;
    }
    let r1 = (w2 * max_a) / s2;
    let r2 = s2 / (w2 * min_a);
    r1.max(r2)
}
