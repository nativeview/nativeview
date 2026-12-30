//! Slicing, global scroll targeting, and MVCP anchor snapshot/restore for [`super::SliverCoordinator`].

use crate::estimator::ItemKey;
use crate::layout::{IndexCatalog, ScrollAlign, ViewportGeometry, VirtualLayout, align_range_target};
use crate::px::{Px16, Px16Sum};
use crate::sliver::sticky::resolve_sliver_sticky_headers;
use crate::sliver::types::{
    ActiveSliver, SliverAnchorSnapshot, SliverCatalogProvider, SliverConstraints,
    SliverPlacedItem, SliverSlice, SliverSliceBuffers,
};
use crate::sliver::{SliverCoordinator, SliverEntry, SliverKind};

impl SliverCoordinator {
    /// Maps `viewport` across all slivers in **O(log S + active_items)** with **zero steady-state
    /// heap allocations** when `buffers` has warm capacity.
    pub fn compute_slice(
        &self,
        viewport: &ViewportGeometry,
        catalogs: &dyn SliverCatalogProvider,
        buffers: &mut SliverSliceBuffers,
    ) -> SliverSlice {
        buffers.clear();
        let count = self.slivers.len();
        let total = self.total_extent();
        let pad_start = Px16Sum::from_px16(self.config.padding_start_px16);
        let pad_end = Px16Sum::from_px16(self.config.padding_end_px16);

        if count == 0 {
            return SliverSlice {
                first_sliver: 0,
                end_sliver: 0,
                leading_spacer_px16: pad_start,
                rendered_extent_px16: Px16Sum::ZERO,
                trailing_spacer_px16: pad_end,
                total_extent_px16: total,
            };
        }

        let vp_start = viewport.scroll_offset_px16;
        let vp_end = vp_start.saturating_add_px16(viewport.viewport_main_px16);
        let range_start = vp_start.saturating_sub_px16(viewport.overscan_before_px16);
        let range_end = vp_end.saturating_add_px16(viewport.overscan_after_px16);

        resolve_sliver_sticky_headers(
            &self.sticky_metas,
            self.has_nested_sticky,
            self.config.sticky_mode,
            count,
            vp_start,
            |idx| self.sliver_offset(idx),
            |idx| self.sliver_end_offset(idx),
            &mut buffers.sticky_headers,
        );

        let gap = self.config.sliver_gap_px16;
        let search_start = range_start.saturating_sub(pad_start);
        let (mut s_idx, mut raw_offset) =
            self.extent_tree
                .lower_bound_with_gap(search_start, Px16::ZERO, gap);

        if s_idx < count {
            let s_ext = self.extent_tree.size_of(s_idx, Px16::ZERO);
            let s_end = pad_start.saturating_add(raw_offset).saturating_add_px16(s_ext);
            if s_end <= range_start && range_start > pad_start {
                raw_offset = raw_offset.saturating_add_px16(s_ext).saturating_add_px16(gap);
                s_idx += 1;
            }
        }

        if s_idx >= count || pad_start.saturating_add(raw_offset) > range_end {
            return SliverSlice {
                first_sliver: s_idx.min(count),
                end_sliver: s_idx.min(count),
                leading_spacer_px16: total,
                rendered_extent_px16: Px16Sum::ZERO,
                trailing_spacer_px16: Px16Sum::ZERO,
                total_extent_px16: total,
            };
        }

        let first_sliver = s_idx;
        let leading_spacer = pad_start.saturating_add(raw_offset);
        let mut cursor = leading_spacer;
        let mut last_end = leading_spacer;

        while s_idx < count {
            if s_idx > first_sliver && cursor >= range_end {
                break;
            }
            let entry = &self.slivers[s_idx];
            let s_ext = Px16Sum::from_px16(self.extent_tree.size_of(s_idx, Px16::ZERO));
            let s_end = cursor.saturating_add(s_ext);

            let local_vp_start = vp_start.saturating_sub(cursor).min(s_ext);
            let local_vp_end = vp_end.saturating_sub(cursor).min(s_ext);
            let local_vp_extent = local_vp_end
                .saturating_sub(local_vp_start)
                .saturating_to_px16();

            let local_range_start = range_start.saturating_sub(cursor).min(s_ext);
            let local_range_end = range_end.saturating_sub(cursor).min(s_ext);
            let leading_ov = local_vp_start
                .saturating_sub(local_range_start)
                .saturating_to_px16();
            let trailing_ov = local_range_end
                .saturating_sub(local_vp_end)
                .saturating_to_px16();

            let constraints = SliverConstraints {
                local_scroll_offset_px16: local_vp_start,
                viewport_extent_px16: local_vp_extent,
                cross_extent_px16: viewport.viewport_cross_px16,
                leading_overscan_px16: leading_ov,
                trailing_overscan_px16: trailing_ov,
            };

            let item_range_start = buffers.items.len();
            self.emit_sliver_items(s_idx, entry, cursor, &constraints, catalogs, buffers);
            let item_range_end = buffers.items.len();

            buffers.active_slivers.push(ActiveSliver {
                sliver_index: s_idx,
                sliver_key: entry.key,
                global_offset_px16: cursor,
                extent_px16: s_ext,
                constraints,
                item_range_start,
                item_range_end,
            });

            last_end = s_end;
            cursor = s_end.saturating_add_px16(gap);
            s_idx += 1;
            if s_end >= range_end {
                break;
            }
        }

        let end_sliver = s_idx;
        let rendered_extent = last_end.saturating_sub(leading_spacer);
        let trailing_spacer = total
            .saturating_sub(leading_spacer)
            .saturating_sub(rendered_extent);

        SliverSlice {
            first_sliver,
            end_sliver,
            leading_spacer_px16: leading_spacer,
            rendered_extent_px16: rendered_extent,
            trailing_spacer_px16: trailing_spacer,
            total_extent_px16: total,
        }
    }

    /// Computes global target scroll offset to align `sliver_index` per `align`.
    pub fn scroll_to_sliver(
        &self,
        sliver_index: usize,
        align: ScrollAlign,
        viewport_main_px16: Px16,
        current_scroll_px16: Px16Sum,
    ) -> Option<Px16Sum> {
        if sliver_index >= self.slivers.len() {
            return None;
        }
        let start = self.sliver_offset(sliver_index);
        let size = self.sliver_extent(sliver_index).saturating_to_px16();
        let total = self.total_extent();
        Some(align_range_target(
            start,
            size,
            align,
            viewport_main_px16,
            current_scroll_px16,
            total,
            (self.config.padding_start_px16, self.config.padding_end_px16),
        ))
    }

    /// Computes global target scroll offset to align `item_index` inside `sliver_index` per `align`.
    pub fn scroll_to_sliver_item(
        &self,
        sliver_index: usize,
        item_index: usize,
        align: ScrollAlign,
        viewport_main_px16: Px16,
        current_scroll_px16: Px16Sum,
    ) -> Option<Px16Sum> {
        let entry = self.slivers.get(sliver_index)?;
        let (local_offset, local_size) = self.item_local_span(&entry.kind, item_index)?;
        let global_start = self.sliver_offset(sliver_index).saturating_add(local_offset);
        let total = self.total_extent();
        Some(align_range_target(
            global_start,
            local_size,
            align,
            viewport_main_px16,
            current_scroll_px16,
            total,
            (self.config.padding_start_px16, self.config.padding_end_px16),
        ))
    }

    /// Captures a key-based MVCP [`SliverAnchorSnapshot`] from the current slice buffers.
    pub fn capture_anchor(
        &self,
        scroll_offset_px16: Px16Sum,
        buffers: &SliverSliceBuffers,
        anchor_end_edge: bool,
    ) -> Option<SliverAnchorSnapshot> {
        if buffers.active_slivers.is_empty() {
            return None;
        }

        let chosen_sliver = if anchor_end_edge {
            buffers.active_slivers.last().copied()
        } else {
            buffers
                .active_slivers
                .iter()
                .copied()
                .find(|s| s.global_end_px16() > scroll_offset_px16)
                .or_else(|| buffers.active_slivers.first().copied())
        };

        if !buffers.items.is_empty() {
            let chosen = if anchor_end_edge {
                buffers.items.last().copied()
            } else {
                buffers
                    .items
                    .iter()
                    .copied()
                    .find(|it| it.global_main_end_px16() > scroll_offset_px16)
            };
            // Only anchor on an item if no earlier (or later, when anchoring the end edge)
            // non-item sliver (`Box`/`StickyHeader`) occupies the target viewport boundary first.
            let sliver_precedes_item = match (chosen_sliver, chosen) {
                (Some(sl), Some(it)) if !anchor_end_edge => sl.sliver_index < it.sliver_index,
                (Some(sl), Some(it)) if anchor_end_edge => sl.sliver_index > it.sliver_index,
                _ => false,
            };
            if let Some(it) = chosen
                && !sliver_precedes_item
            {
                let edge = if anchor_end_edge {
                    it.global_main_end_px16()
                } else {
                    it.global_main_offset_px16
                };
                return Some(SliverAnchorSnapshot {
                    sliver_key: it.sliver_key,
                    last_sliver_index: it.sliver_index,
                    item_anchor: Some((it.local.key, it.local.index)),
                    edge_offset_px16: edge.signed_diff(scroll_offset_px16),
                    anchor_end_edge,
                });
            }
        }

        let chosen = chosen_sliver?;
        let edge = if anchor_end_edge {
            chosen.global_end_px16()
        } else {
            chosen.global_offset_px16
        };
        Some(SliverAnchorSnapshot {
            sliver_key: chosen.sliver_key,
            last_sliver_index: chosen.sliver_index,
            item_anchor: None,
            edge_offset_px16: edge.signed_diff(scroll_offset_px16),
            anchor_end_edge,
        })
    }

    /// Restores the global scroll offset preserving `snapshot`'s visual position after dynamic
    /// sliver growth/shrink, item prepends, or sliver insertions/removals.
    pub fn restore_anchor<F>(
        &self,
        snapshot: SliverAnchorSnapshot,
        viewport_main_px16: Px16,
        resolve_item_key: F,
    ) -> Option<Px16Sum>
    where
        F: Fn(usize, ItemKey, usize) -> Option<usize>,
    {
        let sliver_idx = self.resolve_sliver_key(snapshot.sliver_key, snapshot.last_sliver_index)?;
        let entry = &self.slivers[sliver_idx];
        let sliver_start = self.sliver_offset(sliver_idx);

        let edge = match snapshot.item_anchor {
            Some((item_key, last_item_idx)) => {
                let item_idx = resolve_item_key(sliver_idx, item_key, last_item_idx)?;
                let (local_start, local_size) = self.item_local_span(&entry.kind, item_idx)?;
                let g_start = sliver_start.saturating_add(local_start);
                if snapshot.anchor_end_edge {
                    g_start.saturating_add_px16(local_size)
                } else {
                    g_start
                }
            }
            None => {
                if snapshot.anchor_end_edge {
                    sliver_start.saturating_add(self.sliver_extent(sliver_idx))
                } else {
                    sliver_start
                }
            }
        };

        let desired = edge.apply_signed_delta(snapshot.edge_offset_px16.saturating_neg());
        let max_scroll = self
            .total_extent()
            .saturating_sub_px16(viewport_main_px16);
        Some(desired.min(max_scroll))
    }

    fn resolve_sliver_key(&self, key: ItemKey, hint: usize) -> Option<usize> {
        if let Some(entry) = self.slivers.get(hint)
            && entry.key == key
        {
            return Some(hint);
        }
        self.slivers.iter().position(|e| e.key == key)
    }

    fn item_local_span(&self, kind: &SliverKind, item_index: usize) -> Option<(Px16Sum, Px16)> {
        match kind {
            SliverKind::Box { .. } | SliverKind::StickyHeader { .. } => None,
            SliverKind::Linear { layout, sizes } => {
                let cat = IndexCatalog::new(sizes.len());
                let f = layout.item_frame(item_index, sizes, &cat, Px16::ZERO)?;
                Some((f.main_offset_px16, f.main_size_px16))
            }
            SliverKind::Grid { layout, sizes } => {
                let cat = IndexCatalog::new(sizes.len());
                let f = layout.item_frame(item_index, sizes, &cat, Px16::ZERO)?;
                Some((f.main_offset_px16, f.main_size_px16))
            }
            SliverKind::Masonry { layout, sizes } => {
                let cat = IndexCatalog::new(sizes.len());
                let f = layout.item_frame(item_index, sizes, &cat, Px16::ZERO)?;
                Some((f.main_offset_px16, f.main_size_px16))
            }
            SliverKind::Custom { layout, sizes } => {
                let cat = IndexCatalog::new(sizes.len());
                let f = layout.item_frame(item_index, sizes, &cat, Px16::ZERO)?;
                Some((f.main_offset_px16, f.main_size_px16))
            }
        }
    }

    fn emit_sliver_items(
        &self,
        sliver_index: usize,
        entry: &SliverEntry,
        sliver_global_offset: Px16Sum,
        constraints: &SliverConstraints,
        catalogs: &dyn SliverCatalogProvider,
        buffers: &mut SliverSliceBuffers,
    ) {
        let child_vp = constraints.to_viewport_geometry();
        match &entry.kind {
            SliverKind::Box { .. } | SliverKind::StickyHeader { .. } => return,
            SliverKind::Linear { layout, sizes } => {
                let fallback = IndexCatalog::new(sizes.len());
                let cat = catalogs.catalog_for(sliver_index).unwrap_or(&fallback);
                layout.compute_visible(sizes, cat, &child_vp, &mut buffers.scratch_placed);
            }
            SliverKind::Grid { layout, sizes } => {
                let fallback = IndexCatalog::new(sizes.len());
                let cat = catalogs.catalog_for(sliver_index).unwrap_or(&fallback);
                layout.compute_visible(sizes, cat, &child_vp, &mut buffers.scratch_placed);
            }
            SliverKind::Masonry { layout, sizes } => {
                let fallback = IndexCatalog::new(sizes.len());
                let cat = catalogs.catalog_for(sliver_index).unwrap_or(&fallback);
                layout.compute_visible(sizes, cat, &child_vp, &mut buffers.scratch_placed);
            }
            SliverKind::Custom { layout, sizes } => {
                let fallback = IndexCatalog::new(sizes.len());
                let cat = catalogs.catalog_for(sliver_index).unwrap_or(&fallback);
                layout.compute_visible(sizes, cat, &child_vp, &mut buffers.scratch_placed);
            }
        }

        for &local in &buffers.scratch_placed {
            buffers.items.push(SliverPlacedItem {
                sliver_index,
                sliver_key: entry.key,
                local,
                global_main_offset_px16: sliver_global_offset
                    .saturating_add(local.main_offset_px16),
            });
        }
    }
}
