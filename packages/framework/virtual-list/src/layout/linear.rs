//! Single-axis [`LinearLayout`] implementing [`VirtualLayout`] in O(log N) with zero allocations.

use crate::layout::{
    Axis, InlineDirection, ItemCatalog, NavDirection, PlacedItem, PositioningMode, ScrollAlign,
    ViewportGeometry, VirtualLayout, VisibleWindow,
};
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

/// Configuration for [`LinearLayout`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinearLayoutConfig {
    /// Scroll axis (`Vertical` or `Horizontal`).
    pub axis: Axis,
    /// Inline direction (`Ltr` or `Rtl`, affects horizontal navigation and RTL canvas placement).
    pub direction: InlineDirection,
    /// Placement strategy (`FlowSpacers` default or `PositionedCanvas`).
    pub positioning: PositioningMode,
    /// Inter-item main-axis spacing.
    pub gap_px16: Px16,
    /// Leading content padding before item `0`.
    pub padding_start_px16: Px16,
    /// Trailing content padding after the last item.
    pub padding_end_px16: Px16,
}

/// Single-axis virtual list layout supporting vertical/horizontal, LTR/RTL, gaps, padding, and
/// both spacer and absolute-canvas positioning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinearLayout {
    config: LinearLayoutConfig,
}

impl LinearLayout {
    /// Creates a [`LinearLayout`] from `config`.
    #[inline(always)]
    pub const fn new(config: LinearLayoutConfig) -> Self {
        Self { config }
    }

    /// Returns the active layout configuration.
    #[inline(always)]
    pub const fn config(&self) -> LinearLayoutConfig {
        self.config
    }

    /// Updates the layout configuration.
    #[inline(always)]
    pub fn set_config(&mut self, config: LinearLayoutConfig) {
        self.config = config;
    }

    /// Logical main-axis start offset of `index` including `padding_start` and inter-item gaps.
    #[inline]
    pub fn item_offset(&self, index: usize, sizes: &SizeModel) -> Px16Sum {
        let gap_sum = (index as u64).saturating_mul(u64::from(self.config.gap_px16.raw()));
        Px16Sum::from_px16(self.config.padding_start_px16)
            .saturating_add(sizes.offset_of(index))
            .saturating_add(Px16Sum(gap_sum))
    }

    /// Logical main-axis end offset of `index` (`item_offset(index) + size_of(index)`).
    #[inline]
    pub fn item_end_offset(&self, index: usize, sizes: &SizeModel) -> Px16Sum {
        self.item_offset(index, sizes)
            .saturating_add_px16(sizes.size_of(index))
    }

    /// Finds the item index at logical `offset_px16` in O(log N).
    #[inline]
    pub fn index_at_offset(&self, offset_px16: Px16Sum, sizes: &SizeModel) -> usize {
        let len = sizes.len();
        if len == 0 {
            return 0;
        }
        let after_pad = offset_px16.saturating_sub_px16(self.config.padding_start_px16);
        let (idx, _) = sizes.lower_bound_with_gap(after_pad, self.config.gap_px16);
        idx.min(len - 1)
    }
}

impl VirtualLayout for LinearLayout {
    #[inline(always)]
    fn axis(&self) -> Axis {
        self.config.axis
    }

    #[inline(always)]
    fn direction(&self) -> InlineDirection {
        self.config.direction
    }

    #[inline(always)]
    fn positioning(&self) -> PositioningMode {
        self.config.positioning
    }

    #[inline]
    fn total_extent(&self, sizes: &SizeModel) -> Px16Sum {
        let len = sizes.len();
        let padding = u64::from(self.config.padding_start_px16.raw())
            .saturating_add(u64::from(self.config.padding_end_px16.raw()));
        if len == 0 {
            return Px16Sum(padding);
        }
        let gaps = (len.saturating_sub(1) as u64)
            .saturating_mul(u64::from(self.config.gap_px16.raw()));
        sizes
            .total_extent()
            .saturating_add(Px16Sum(gaps))
            .saturating_add(Px16Sum(padding))
    }

    fn item_frame(
        &self,
        index: usize,
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        viewport_cross_px16: Px16,
    ) -> Option<PlacedItem> {
        let len = sizes.len().min(catalog.len());
        if index >= len {
            return None;
        }
        Some(PlacedItem {
            index,
            key: catalog.key(index),
            item_type: catalog.item_type(index),
            main_offset_px16: self.item_offset(index, sizes),
            cross_offset_px16: Px16::ZERO,
            main_size_px16: sizes.size_of(index),
            cross_size_px16: viewport_cross_px16,
            measured: sizes.is_measured(index),
        })
    }

    #[inline]
    fn item_start(&self, index: usize, sizes: &SizeModel) -> Option<Px16Sum> {
        (index < sizes.len()).then(|| self.item_offset(index, sizes))
    }

    fn compute_visible(
        &self,
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        viewport: &ViewportGeometry,
        out: &mut Vec<PlacedItem>,
    ) -> VisibleWindow {
        out.clear();
        let len = sizes.len().min(catalog.len());
        let total = self.total_extent(sizes);
        let pad_start = Px16Sum::from_px16(self.config.padding_start_px16);
        let pad_end = Px16Sum::from_px16(self.config.padding_end_px16);

        if len == 0 {
            return VisibleWindow {
                start_index: 0,
                end_index: 0,
                leading_spacer_px16: pad_start,
                rendered_extent_px16: Px16Sum::ZERO,
                trailing_spacer_px16: pad_end,
                total_extent_px16: total,
                positioning: self.config.positioning,
            };
        }

        let range_start = viewport
            .scroll_offset_px16
            .saturating_sub_px16(viewport.overscan_before_px16);
        let range_end = viewport
            .scroll_offset_px16
            .saturating_add_px16(viewport.viewport_main_px16)
            .saturating_add_px16(viewport.overscan_after_px16);

        let gap = self.config.gap_px16;
        let search_start = range_start.saturating_sub(pad_start);
        let (mut idx, mut raw_offset) = sizes.lower_bound_with_gap(search_start, gap);

        // If `search_start` landed inside the inter-item gap after `idx`, step to `idx + 1`.
        if idx < len {
            let item_end = pad_start
                .saturating_add(raw_offset)
                .saturating_add_px16(sizes.size_of(idx));
            if item_end <= range_start && range_start > pad_start {
                raw_offset = raw_offset
                    .saturating_add_px16(sizes.size_of(idx))
                    .saturating_add_px16(gap);
                idx += 1;
            }
        }

        if idx >= len || pad_start.saturating_add(raw_offset) > range_end {
            return VisibleWindow {
                start_index: idx.min(len),
                end_index: idx.min(len),
                leading_spacer_px16: total,
                rendered_extent_px16: Px16Sum::ZERO,
                trailing_spacer_px16: Px16Sum::ZERO,
                total_extent_px16: total,
                positioning: self.config.positioning,
            };
        }

        let start_index = idx;
        let leading_spacer = pad_start.saturating_add(raw_offset);
        let mut cursor = leading_spacer;
        let mut last_end = leading_spacer;

        while idx < len {
            let size = sizes.size_of(idx);
            let item_end = cursor.saturating_add_px16(size);
            if idx > start_index && cursor >= range_end {
                break;
            }
            out.push(PlacedItem {
                index: idx,
                key: catalog.key(idx),
                item_type: catalog.item_type(idx),
                main_offset_px16: cursor,
                cross_offset_px16: Px16::ZERO,
                main_size_px16: size,
                cross_size_px16: viewport.viewport_cross_px16,
                measured: sizes.is_measured(idx),
            });
            last_end = item_end;
            cursor = item_end.saturating_add_px16(gap);
            idx += 1;
            if item_end >= range_end {
                break;
            }
        }

        let end_index = idx;
        let rendered_extent = last_end.saturating_sub(leading_spacer);
        let trailing_spacer = total
            .saturating_sub(leading_spacer)
            .saturating_sub(rendered_extent);

        VisibleWindow {
            start_index,
            end_index,
            leading_spacer_px16: leading_spacer,
            rendered_extent_px16: rendered_extent,
            trailing_spacer_px16: trailing_spacer,
            total_extent_px16: total,
            positioning: self.config.positioning,
        }
    }

    fn scroll_target_for_index(
        &self,
        index: usize,
        align: ScrollAlign,
        sizes: &SizeModel,
        viewport_main_px16: Px16,
        current_scroll_px16: Px16Sum,
    ) -> Option<Px16Sum> {
        let len = sizes.len();
        if index >= len {
            return None;
        }
        let total = self.total_extent(sizes);
        let max_scroll = total.saturating_sub_px16(viewport_main_px16);
        let item_start = self.item_offset(index, sizes);
        let item_size = sizes.size_of(index);
        let item_end = item_start.saturating_add_px16(item_size);
        let vp_end = current_scroll_px16.saturating_add_px16(viewport_main_px16);

        let raw_target = match align {
            ScrollAlign::Start => item_start,
            ScrollAlign::End => item_end.saturating_sub_px16(viewport_main_px16),
            ScrollAlign::Center => {
                let half_item = Px16Sum(u64::from(item_size.raw()) / 2);
                let half_vp = Px16Sum(u64::from(viewport_main_px16.raw()) / 2);
                item_start.saturating_add(half_item).saturating_sub(half_vp)
            }
            ScrollAlign::Nearest => {
                if item_start >= current_scroll_px16 && item_end <= vp_end {
                    current_scroll_px16
                } else if item_start < current_scroll_px16 || item_size >= viewport_main_px16 {
                    item_start
                } else {
                    item_end.saturating_sub_px16(viewport_main_px16)
                }
            }
        };

        Some(raw_target.min(max_scroll))
    }

    fn navigate(
        &self,
        current_index: usize,
        direction: NavDirection,
        sizes: &SizeModel,
        viewport_main_px16: Px16,
    ) -> Option<usize> {
        let len = sizes.len();
        if len == 0 {
            return None;
        }
        let cur = current_index.min(len - 1);
        match direction {
            NavDirection::Home => Some(0),
            NavDirection::End => Some(len - 1),
            NavDirection::Up if self.config.axis == Axis::Vertical => Some(cur.saturating_sub(1)),
            NavDirection::Down if self.config.axis == Axis::Vertical => Some((cur + 1).min(len - 1)),
            NavDirection::Left if self.config.axis == Axis::Horizontal => match self.config.direction
            {
                InlineDirection::Ltr => Some(cur.saturating_sub(1)),
                InlineDirection::Rtl => Some((cur + 1).min(len - 1)),
            },
            NavDirection::Right if self.config.axis == Axis::Horizontal => {
                match self.config.direction {
                    InlineDirection::Ltr => Some((cur + 1).min(len - 1)),
                    InlineDirection::Rtl => Some(cur.saturating_sub(1)),
                }
            }
            NavDirection::PageUp => {
                let cur_offset = self.item_offset(cur, sizes);
                let target = cur_offset.saturating_sub_px16(viewport_main_px16);
                let next = self.index_at_offset(target, sizes);
                Some(if next == cur { cur.saturating_sub(1) } else { next })
            }
            NavDirection::PageDown => {
                let cur_offset = self.item_offset(cur, sizes);
                let target = cur_offset.saturating_add_px16(viewport_main_px16);
                let next = self.index_at_offset(target, sizes);
                Some(if next == cur {
                    (cur + 1).min(len - 1)
                } else {
                    next
                })
            }
            NavDirection::Up | NavDirection::Down | NavDirection::Left | NavDirection::Right => {
                None
            }
        }
    }
}
