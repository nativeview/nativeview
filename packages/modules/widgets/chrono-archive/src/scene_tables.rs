//! Zero-copy typed readers over [`NvSceneView`] tables, slabs, facts, and [`ResourceLookup`].

use nativeview_abi::table::{NvTableView, TableKey, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_LEN};
use nativeview_abi::{
    Key64, NvLayoutRect, NvNodeRow, NvSceneView, SceneFact, NV_BOX_KIND_NONE,
    NV_NODE_ROW_FLAG_LIVE, NV_RUNTIME_SCHEMA_HASH,
};
use nativeview_adaptive_paint::{AdaptivePaint, SystemColor};
use nativeview_store::{FlatResource, NvTable, ResProp, ResourceId, Rgba, StrProp, TextRes};
use nativeview_tables::tables::{FontStyle, TextAlign, Typography, Visual};

use crate::display_list::{ColorHdr, DlTextAlign};
use crate::error::ChronoError;

/// Trait for resolving [`ResourceId`] payloads alongside a borrowed [`NvSceneView`].
pub trait ResourceLookup {
    /// Returns `(FlatResource::KIND, canonical_word_bytes)` for `id`, or `None` if absent/stale.
    fn resource_payload(&self, id: ResourceId) -> Option<(Key64, &[u8])>;
}

/// Empty resource lookup for scenes without resources.
pub struct EmptyResources;

impl ResourceLookup for EmptyResources {
    #[inline]
    fn resource_payload(&self, _id: ResourceId) -> Option<(Key64, &[u8])> {
        None
    }
}

/// Borrowed safe view over a validated [`NvSceneView`] and its resource store.
pub struct SceneCursor<'a> {
    rows: &'a [NvNodeRow],
    rects: &'a [NvLayoutRect],
    text_slab: &'a [u8],
    children_slab: &'a [u32],
    tables: &'a [NvTableView],
    box_kinds: Option<&'a [u8]>,
    resources: &'a dyn ResourceLookup,
}

impl<'a> SceneCursor<'a> {
    /// Validates and wraps a borrowed [`NvSceneView`].
    ///
    /// # Safety
    /// Every non-null slab pointer in `view` (`rows`, `rects`, `text_slab`, `children_slab`,
    /// `tables`, `facts`, and per-table `rows`/`row_index_dir`/`row_index_pages`) must be validly
    /// aligned, readable for its declared element count, and remain immutable for `'a`.
    pub unsafe fn open(
        view: &'a NvSceneView,
        resources: &'a dyn ResourceLookup,
    ) -> Result<Self, ChronoError> {
        if view.schema_hash != NV_RUNTIME_SCHEMA_HASH {
            return Err(ChronoError::InvalidScene("NvSceneView schema_hash mismatch"));
        }
        let cap = view.node_capacity as usize;
        if cap == 0
            || view.rows.is_null()
            || view.rects.is_null()
            || !view.rows.is_aligned()
            || !view.rects.is_aligned()
            || cap.checked_mul(core::mem::size_of::<NvNodeRow>()).is_none_or(|b| b > isize::MAX as usize)
            || cap.checked_mul(core::mem::size_of::<NvLayoutRect>()).is_none_or(|b| b > isize::MAX as usize)
        {
            return Err(ChronoError::InvalidScene("invalid or null rows/rects"));
        }
        // SAFETY: Caller upholds `NvSceneView` validity contract and we verified non-null, aligned,
        // and byte-length <= `isize::MAX`.
        let rows = unsafe { core::slice::from_raw_parts(view.rows, cap) };
        // SAFETY: Verified non-null, aligned, and byte-length <= `isize::MAX`.
        let rects = unsafe { core::slice::from_raw_parts(view.rects, cap) };
        let text_slab = if view.text_slab_len > 0 && !view.text_slab.is_null() {
            // SAFETY: Caller guarantees `text_slab` has `text_slab_len` readable bytes.
            unsafe { core::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) }
        } else {
            &[]
        };
        let children_slab = if view.children_slab_len > 0
            && !view.children_slab.is_null()
            && view.children_slab.is_aligned()
        {
            // SAFETY: Caller guarantees `children_slab` has `children_slab_len` aligned `u32` entries.
            unsafe {
                core::slice::from_raw_parts(view.children_slab, view.children_slab_len as usize)
            }
        } else {
            &[]
        };
        let tables = if view.table_count > 0 && !view.tables.is_null() && view.tables.is_aligned() {
            // SAFETY: Caller guarantees `tables` has `table_count` aligned descriptors.
            unsafe { core::slice::from_raw_parts(view.tables, view.table_count as usize) }
        } else {
            &[]
        };

        let mut box_kinds = None;
        if view.fact_count > 0 && !view.facts.is_null() && view.facts.is_aligned() {
            // SAFETY: Caller guarantees `facts` has `fact_count` aligned descriptors.
            let facts = unsafe { core::slice::from_raw_parts(view.facts, view.fact_count as usize) };
            for fact in facts {
                if fact.fact_id == Key64(SceneFact::BoxKinds.id())
                    && !fact.data.is_null()
                    && (fact.count as usize) >= cap
                {
                    // SAFETY: `BoxKinds` fact is a byte slab of length `fact.count`.
                    box_kinds = Some(unsafe {
                        core::slice::from_raw_parts(fact.data.cast::<u8>(), fact.count as usize)
                    });
                    break;
                }
            }
        }

        Ok(Self { rows, rects, text_slab, children_slab, tables, box_kinds, resources })
    }

    #[inline]
    pub fn node_capacity(&self) -> usize {
        self.rows.len()
    }

    #[inline]
    pub fn row(&self, idx: usize) -> Option<&'a NvNodeRow> {
        let r = self.rows.get(idx)?;
        if (r.flags & NV_NODE_ROW_FLAG_LIVE) == 0 {
            return None;
        }
        Some(r)
    }

    #[inline]
    pub fn rect(&self, idx: usize) -> NvLayoutRect {
        self.rects.get(idx).copied().unwrap_or_default()
    }

    #[inline]
    pub fn is_box_none(&self, idx: usize) -> bool {
        self.box_kinds
            .and_then(|bk| bk.get(idx).copied())
            .is_some_and(|k| k == NV_BOX_KIND_NONE)
    }

    /// Finds the root live node (`parent == 0`, index >= 1).
    pub fn root_node(&self) -> Option<usize> {
        for (idx, r) in self.rows.iter().enumerate().skip(1) {
            if (r.flags & NV_NODE_ROW_FLAG_LIVE) != 0 && r.parent == 0 {
                return Some(idx);
            }
        }
        None
    }

    /// Returns child node indices for `idx`.
    pub fn children_indices(&self, idx: usize) -> Vec<usize> {
        let Some(r) = self.row(idx) else {
            return Vec::new();
        };
        let off = r.child_off as usize;
        let len = r.child_len as usize;
        let Some(slice) = self.children_slab.get(off..off.saturating_add(len)) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(slice.len());
        for &raw_id in slice {
            let child_idx = (raw_id & 0x00FF_FFFF) as usize;
            if child_idx > 0 && child_idx < self.rows.len() {
                out.push(child_idx);
            }
        }
        out
    }

    /// Finds a published table by [`TableKey`].
    pub fn find_table(&self, key: TableKey) -> Option<&'a NvTableView> {
        let lo = key.0 as u32;
        let hi = (key.0 >> 32) as u32;
        self.tables.iter().find(|t| t.key_lo == lo && t.key_hi == hi)
    }

    /// Returns the raw word slice of `table` for node `idx`, or `None` if unattached.
    pub fn table_words(&self, table: &'a NvTableView, idx: usize) -> Option<&'a [u32]> {
        if table.rows.is_null() || table.words == 0 {
            return None;
        }
        let node_row = self.row(idx)?;
        let slot = table.slot as usize;
        if slot >= 128 || (node_row.table_set[slot / 32] & (1u32 << (slot % 32))) == 0 {
            return None;
        }
        let row_idx = if table.row_index_dir.is_null() {
            if idx >= table.row_count as usize {
                return None;
            }
            idx
        } else {
            if table.row_index_pages.is_null()
                || !table.row_index_dir.is_aligned()
                || !table.row_index_pages.is_aligned()
            {
                return None;
            }
            let page_len = NV_ROW_INDEX_PAGE_LEN as usize;
            let page_slot = idx / page_len;
            if page_slot >= table.row_index_dir_len as usize {
                return None;
            }
            // SAFETY: `SceneCursor::open` contract guarantees `row_index_dir` has `row_index_dir_len` entries.
            let dir = unsafe {
                core::slice::from_raw_parts(table.row_index_dir, table.row_index_dir_len as usize)
            };
            let page_idx = dir[page_slot];
            if page_idx == NV_ROW_INDEX_NO_PAGE || page_idx >= table.row_index_page_count {
                return None;
            }
            let total_page_entries = (table.row_index_page_count as usize).checked_mul(page_len)?;
            // SAFETY: Checked non-null, aligned, and `checked_mul` above.
            let pages = unsafe {
                core::slice::from_raw_parts(table.row_index_pages, total_page_entries)
            };
            let entry = pages[(page_idx as usize) * page_len + (idx % page_len)];
            if entry == 0 {
                return None;
            }
            (entry - 1) as usize
        };
        if row_idx >= table.row_count as usize || !table.rows.is_aligned() {
            return None;
        }
        let w = table.words as usize;
        let total_words = (table.row_count as usize).checked_mul(w)?;
        // SAFETY: `table.rows` contains `row_count * words` `u32` values.
        let all = unsafe { core::slice::from_raw_parts(table.rows, total_words) };
        all.get(row_idx * w..(row_idx + 1) * w)
    }

    /// Reads a typed `NvTable` row slice for node `idx`.
    pub fn words_of<T: NvTable>(&self, idx: usize) -> Option<&'a [u32]> {
        let table = self.find_table(T::DESC.key)?;
        self.table_words(table, idx)
    }

    /// Reads a `StrProp` string slice from `text_slab`.
    pub fn read_str<T: NvTable>(&self, row: &[u32], prop: StrProp<T>) -> &'a str {
        let w = usize::from(prop.word());
        let Some(&off) = row.get(w) else { return "" };
        let Some(&len) = row.get(w + 1) else { return "" };
        if len == 0 {
            return "";
        }
        let start = off as usize;
        let end = start.saturating_add(len as usize);
        self.text_slab
            .get(start..end)
            .and_then(|b| core::str::from_utf8(b).ok())
            .unwrap_or("")
    }

    /// Reads a `ResProp` raw resource payload bytes (verifying `FlatResource::KIND`).
    pub fn read_resource_bytes<T: NvTable, R: FlatResource>(
        &self,
        row: &[u32],
        prop: ResProp<T, R>,
    ) -> Option<&'a [u8]> {
        let raw_id = *row.get(usize::from(prop.word()))?;
        if raw_id == 0 {
            return None;
        }
        let id = ResourceId::new(raw_id & 0x00FF_FFFF, (raw_id >> 24) as u8);
        let (kind, bytes) = self.resources.resource_payload(id)?;
        if kind != R::KIND {
            return None;
        }
        Some(bytes)
    }

    /// Reads a resource payload as aligned little-endian `u32` words.
    pub fn read_resource_words<T: NvTable, R: FlatResource>(
        &self,
        row: &[u32],
        prop: ResProp<T, R>,
    ) -> Option<Vec<u32>> {
        let bytes = self.read_resource_bytes(row, prop)?;
        if bytes.len() % 4 != 0 {
            return None;
        }
        let mut out = Vec::with_capacity(bytes.len() / 4);
        for chunk in bytes.as_chunks::<4>().0 {
            out.push(u32::from_le_bytes(*chunk));
        }
        Some(out)
    }
}

/// Inherited typography state cascaded down the widget tree during compilation.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTypography {
    pub color: Rgba,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub monospace: bool,
    pub align: DlTextAlign,
    pub max_lines: Option<u64>,
    pub letter_spacing: f32,
    pub line_spacing: f32,
}

impl Default for ResolvedTypography {
    fn default() -> Self {
        Self {
            color: Rgba::new(255, 255, 255, 255),
            font_size: 14.0,
            font_weight: 400,
            italic: false,
            monospace: false,
            align: DlTextAlign::Leading,
            max_lines: None,
            letter_spacing: 0.0,
            line_spacing: 0.0,
        }
    }
}

impl ResolvedTypography {
    /// Applies explicit overrides from `node`'s `nv.typography` row (word 0 explicit mask).
    pub fn cascade_from(&self, scene: &SceneCursor<'_>, idx: usize, is_dark: bool) -> Self {
        let mut next = self.clone();
        if let Some(row) = scene.words_of::<Typography>(idx) {
            let mask = row.first().copied().unwrap_or(0);
            if (mask & Typography::COLOR.explicit_mask()) != 0 {
                next.color = Typography::COLOR.get(row);
            }
            if (mask & Typography::FONT_SIZE.explicit_mask()) != 0 {
                let sz = Typography::FONT_SIZE.get(row);
                if sz.is_finite() && sz > 0.0 {
                    next.font_size = sz;
                }
            }
            if (mask & Typography::FONT_WEIGHT.explicit_mask()) != 0 {
                let w = Typography::FONT_WEIGHT.get(row);
                if w > 0 {
                    next.font_weight = w;
                }
            }
            if (mask & Typography::FONT_STYLE.explicit_mask()) != 0 {
                next.italic = matches!(Typography::FONT_STYLE.get(row), FontStyle::Italic);
            }
            if let Some(fam_bytes) = scene.read_resource_bytes(row, Typography::FONT_FAMILY) {
                if let Some(fam) = TextRes::decode_bytes(fam_bytes) {
                    if !fam.is_empty() {
                        next.monospace = fam.contains("mono") || fam.contains("Mono") || fam.contains("Code");
                    }
                }
            }
            if (mask & Typography::TEXT_ALIGN.explicit_mask()) != 0 {
                next.align = match Typography::TEXT_ALIGN.get(row) {
                    TextAlign::Center => DlTextAlign::Center,
                    TextAlign::Right | TextAlign::End => DlTextAlign::Trailing,
                    _ => DlTextAlign::Leading,
                };
            }
            if (mask & Typography::MAX_LINES.explicit_mask()) != 0 {
                next.max_lines = Typography::MAX_LINES.get(row).map(|nz| u64::from(nz.get()));
            }
            if (mask & Typography::LETTER_SPACING.explicit_mask()) != 0 {
                let ls = Typography::LETTER_SPACING.get(row);
                if ls.is_finite() {
                    next.letter_spacing = ls;
                }
            }
        }
        if let Some(ap) = scene.words_of::<AdaptivePaint>(idx) {
            let fg_sys = AdaptivePaint::FG_SYSTEM.get(ap);
            if fg_sys != SystemColor::None {
                next.color = resolve_system_color(fg_sys, is_dark);
            } else if is_dark
                && let Some(dark_fg) = AdaptivePaint::DARK_FG.get(ap)
            {
                next.color = dark_fg;
            }
        }
        next
    }
}

/// Resolves `Visual` + `AdaptivePaint` background color for `is_dark`.
pub fn resolve_bg_color(scene: &SceneCursor<'_>, idx: usize, is_dark: bool) -> Rgba {
    if let Some(ap) = scene.words_of::<AdaptivePaint>(idx) {
        let sys = AdaptivePaint::BG_SYSTEM.get(ap);
        if sys != SystemColor::None {
            return resolve_system_color(sys, is_dark);
        }
        if is_dark
            && let Some(dark_bg) = AdaptivePaint::DARK_BG.get(ap)
        {
            return dark_bg;
        }
    }
    scene
        .words_of::<Visual>(idx)
        .map(|row| Visual::BACKGROUND.get(row))
        .unwrap_or(Rgba::TRANSPARENT)
}

/// Resolves `Visual` + `AdaptivePaint` border color for `is_dark`.
pub fn resolve_border_color(scene: &SceneCursor<'_>, idx: usize, is_dark: bool) -> Rgba {
    if let Some(ap) = scene.words_of::<AdaptivePaint>(idx) {
        let sys = AdaptivePaint::BORDER_SYSTEM.get(ap);
        if sys != SystemColor::None {
            return resolve_system_color(sys, is_dark);
        }
        if is_dark
            && let Some(dark_border) = AdaptivePaint::DARK_BORDER.get(ap)
        {
            return dark_border;
        }
    }
    scene
        .words_of::<Visual>(idx)
        .map(|row| Visual::BORDER_COLOR.get(row))
        .unwrap_or(Rgba::TRANSPARENT)
}

/// Maps `SystemColor` to iOS Light/Dark HIG palette colors.
pub fn resolve_system_color(role: SystemColor, is_dark: bool) -> Rgba {
    match (role, is_dark) {
        (SystemColor::None, _) => Rgba::TRANSPARENT,
        (SystemColor::SurfaceCanvas, false) => Rgba::new(242, 242, 247, 255),
        (SystemColor::SurfaceCanvas, true) => Rgba::new(14, 15, 22, 255),
        (SystemColor::SurfaceBase, false) => Rgba::new(255, 255, 255, 255),
        (SystemColor::SurfaceBase, true) => Rgba::new(24, 26, 36, 255),
        (SystemColor::SurfaceElevated, false) => Rgba::new(255, 255, 255, 255),
        (SystemColor::SurfaceElevated, true) => Rgba::new(36, 38, 52, 255),
        (SystemColor::SurfaceSubtle, false) => Rgba::new(229, 229, 234, 255),
        (SystemColor::SurfaceSubtle, true) => Rgba::new(44, 46, 62, 255),
        (SystemColor::LabelPrimary, false) => Rgba::new(17, 17, 20, 255),
        (SystemColor::LabelPrimary, true) => Rgba::new(248, 249, 252, 255),
        (SystemColor::LabelSecondary, false) => Rgba::new(60, 60, 67, 180),
        (SystemColor::LabelSecondary, true) => Rgba::new(235, 235, 245, 170),
        (SystemColor::LabelTertiary, false) => Rgba::new(60, 60, 67, 110),
        (SystemColor::LabelTertiary, true) => Rgba::new(235, 235, 245, 100),
        (SystemColor::BorderSubtle, false) => Rgba::new(60, 60, 67, 40),
        (SystemColor::BorderSubtle, true) => Rgba::new(255, 255, 255, 36),
        (SystemColor::BorderStrong, false) => Rgba::new(60, 60, 67, 90),
        (SystemColor::BorderStrong, true) => Rgba::new(255, 255, 255, 76),
        (SystemColor::Accent, false) => Rgba::new(0, 122, 255, 255),
        (SystemColor::Accent, true) => Rgba::new(10, 132, 255, 255),
        (SystemColor::OnAccent, _) => Rgba::new(255, 255, 255, 255),
        (SystemColor::AccentSubtle, false) => Rgba::new(0, 122, 255, 34),
        (SystemColor::AccentSubtle, true) => Rgba::new(10, 132, 255, 52),
        (SystemColor::Success, false) => Rgba::new(52, 199, 89, 255),
        (SystemColor::Success, true) => Rgba::new(48, 209, 88, 255),
        (SystemColor::Warning, false) => Rgba::new(255, 149, 0, 255),
        (SystemColor::Warning, true) => Rgba::new(255, 159, 10, 255),
        (SystemColor::Danger, false) => Rgba::new(255, 59, 48, 255),
        (SystemColor::Danger, true) => Rgba::new(255, 69, 58, 255),
        (SystemColor::Info, false) => Rgba::new(50, 173, 230, 255),
        (SystemColor::Info, true) => Rgba::new(100, 210, 255, 255),
    }
}

/// Converts [`Rgba`] to [`ColorHdr`], returning `None` if fully transparent.
#[inline]
pub fn visible_color(c: Rgba) -> Option<ColorHdr> {
    if c.a() == 0 { None } else { Some(ColorHdr::from_rgba(c)) }
}
