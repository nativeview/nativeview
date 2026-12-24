//! Declarative [`Sliver`] descriptors and fluent builders for [`super::SliverScrollView`].

use nativeview_reactive::Callback;
use nativeview_view::AnyView;

use crate::estimator::{ItemKey, ItemType};
use crate::layout::{
    Axis, InlineDirection, GridColumns, GridLayout, GridLayoutConfig, LinearLayout, LinearLayoutConfig,
    MasonryLayout, MasonryLayoutConfig, MasonryPlacement, PositioningMode, VirtualLayout,
};
use crate::px::Px16;
use crate::size_model::{SizeModel, SizeModelConfig};
use crate::sliver::{SliverKind, SliverStickyPlacement};
use crate::sticky::StickyMode;
use crate::view::sliver::builders::{
    SliverCustomBuilder, SliverGridBuilder, SliverListBuilder, SliverMasonryBuilder,
};

pub(crate) enum SliverRenderSpec {
    Box {
        render: Callback<(), AnyView>,
        fixed_extent: bool,
    },
    StickyHeader {
        render: Callback<(), AnyView>,
        render_pinned: Option<Callback<SliverStickyPlacement, AnyView>>,
        fixed_extent: bool,
    },
    Items {
        render_item: Option<Callback<usize, AnyView>>,
        render_placeholder: Option<Callback<usize, AnyView>>,
        get_key: Option<Callback<usize, ItemKey>>,
        get_item_type: Option<Callback<usize, ItemType>>,
        get_col_span: Option<Callback<(usize, usize), usize>>,
        fixed_item_size: Option<f32>,
    },
}

pub(crate) enum SliverBlueprint {
    Box {
        extent_px: f32,
    },
    StickyHeader {
        extent_px: f32,
        mode: StickyMode,
        level: u8,
        section_sliver_count: Option<usize>,
    },
    List {
        item_count: usize,
        item_size_estimate: f32,
        fixed_item_size: Option<f32>,
        gap: f32,
        padding_start: f32,
        padding_end: f32,
    },
    Grid {
        item_count: usize,
        columns: GridColumns,
        item_size_estimate: f32,
        fixed_item_size: Option<f32>,
        main_gap: f32,
        cross_gap: f32,
        padding_start: f32,
        padding_end: f32,
        cross_padding_start: f32,
        cross_padding_end: f32,
    },
    Masonry {
        item_count: usize,
        columns: GridColumns,
        placement: MasonryPlacement,
        item_size_estimate: f32,
        fixed_item_size: Option<f32>,
        main_gap: f32,
        cross_gap: f32,
        padding_start: f32,
        padding_end: f32,
        cross_padding_start: f32,
        cross_padding_end: f32,
    },
    Custom {
        item_count: usize,
        item_size_estimate: f32,
        fixed_item_size: Option<f32>,
        layout: Box<dyn VirtualLayout>,
    },
}

/// Declarative section descriptor mounted inside a [`super::SliverScrollView`].
pub struct Sliver {
    pub(crate) key: ItemKey,
    pub(crate) blueprint: SliverBlueprint,
    pub(crate) render: SliverRenderSpec,
}

impl Sliver {
    /// Creates a box sliver (hero banner, header, empty state, footer) that auto-measures via
    /// `.on_resize(...)` unless `.fixed_extent(true)` is set.
    pub fn box_view(
        key: impl Into<ItemKey>,
        estimated_extent: f32,
        render: impl Fn() -> AnyView + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            blueprint: SliverBlueprint::Box {
                extent_px: estimated_extent,
            },
            render: SliverRenderSpec::Box {
                render: Callback::new(move |()| render()),
                fixed_extent: false,
            },
        }
    }

    /// Creates a sticky section header sliver supporting [`StickyMode::Push`] and
    /// [`StickyMode::Stack`].
    pub fn sticky_header(
        key: impl Into<ItemKey>,
        estimated_extent: f32,
        mode: StickyMode,
        render: impl Fn() -> AnyView + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            blueprint: SliverBlueprint::StickyHeader {
                extent_px: estimated_extent,
                mode,
                level: 0,
                section_sliver_count: None,
            },
            render: SliverRenderSpec::StickyHeader {
                render: Callback::new(move |()| render()),
                render_pinned: None,
                fixed_extent: false,
            },
        }
    }

    /// Starts building a virtualized linear list sliver backed by [`LinearLayout`].
    pub fn list(key: impl Into<ItemKey>, item_count: usize) -> SliverListBuilder {
        SliverListBuilder {
            key: key.into(),
            item_count,
            item_size_estimate: 48.0,
            fixed_item_size: None,
            gap: 0.0,
            padding_start: 0.0,
            padding_end: 0.0,
            get_key: None,
            render_placeholder: None,
            get_item_type: None,
        }
    }

    /// Starts building a virtualized multi-column grid sliver backed by [`GridLayout`].
    pub fn grid(
        key: impl Into<ItemKey>,
        item_count: usize,
        columns: GridColumns,
    ) -> SliverGridBuilder {
        SliverGridBuilder {
            key: key.into(),
            item_count,
            columns,
            item_size_estimate: 120.0,
            fixed_item_size: None,
            main_gap: 0.0,
            cross_gap: 0.0,
            padding_start: 0.0,
            padding_end: 0.0,
            cross_padding_start: 0.0,
            cross_padding_end: 0.0,
            get_key: None,
            render_placeholder: None,
            get_item_type: None,
            get_col_span: None,
        }
    }

    /// Starts building a virtualized waterfall masonry sliver backed by [`MasonryLayout`].
    pub fn masonry(
        key: impl Into<ItemKey>,
        item_count: usize,
        columns: GridColumns,
    ) -> SliverMasonryBuilder {
        SliverMasonryBuilder {
            key: key.into(),
            item_count,
            columns,
            placement: MasonryPlacement::ShortestColumn,
            item_size_estimate: 140.0,
            fixed_item_size: None,
            main_gap: 0.0,
            cross_gap: 0.0,
            padding_start: 0.0,
            padding_end: 0.0,
            cross_padding_start: 0.0,
            cross_padding_end: 0.0,
            get_key: None,
            render_placeholder: None,
            get_item_type: None,
            get_col_span: None,
        }
    }

    /// Starts building a custom sliver backed by any user [`VirtualLayout`].
    pub fn custom<L: VirtualLayout + 'static>(
        key: impl Into<ItemKey>,
        item_count: usize,
        layout: L,
    ) -> SliverCustomBuilder {
        SliverCustomBuilder {
            key: key.into(),
            item_count,
            item_size_estimate: 48.0,
            fixed_item_size: None,
            layout: Box::new(layout),
            get_key: None,
            render_placeholder: None,
            get_item_type: None,
        }
    }

    /// Disables `.on_resize` auto-measurement on a `Box` or `StickyHeader` sliver when `true`.
    pub fn fixed_extent(mut self, fixed: bool) -> Self {
        match &mut self.render {
            SliverRenderSpec::Box { fixed_extent, .. }
            | SliverRenderSpec::StickyHeader { fixed_extent, .. } => *fixed_extent = fixed,
            SliverRenderSpec::Items { .. } => {}
        }
        self
    }

    /// Sets the hierarchical nesting level (`0` = outermost) on a `StickyHeader` sliver.
    pub fn level(mut self, level: u8) -> Self {
        if let SliverBlueprint::StickyHeader { level: cur, .. } = &mut self.blueprint {
            *cur = level;
        }
        self
    }

    /// Restricts a `StickyHeader` sliver to stay pinned only through `following_slivers`.
    pub fn section_sliver_count(mut self, following_slivers: usize) -> Self {
        if let SliverBlueprint::StickyHeader {
            section_sliver_count,
            ..
        } = &mut self.blueprint
        {
            *section_sliver_count = Some(following_slivers);
        }
        self
    }

    /// Sets a custom pinned-overlay renderer receiving [`SliverStickyPlacement`] for a
    /// `StickyHeader` sliver.
    pub fn render_pinned(
        mut self,
        render: impl Fn(SliverStickyPlacement) -> AnyView + 'static,
    ) -> Self {
        if let SliverRenderSpec::StickyHeader { render_pinned, .. } = &mut self.render {
            *render_pinned = Some(Callback::new(render));
        }
        self
    }

    pub(crate) fn into_kind_and_meta(
        self,
        axis: Axis,
        direction: InlineDirection,
        viewport_cross_px16: Px16,
    ) -> (ItemKey, SliverKind, Option<usize>, SliverRenderSpec) {
        let key = self.key;
        let render = self.render;
        let col_span_cb = match &render {
            SliverRenderSpec::Items { get_col_span, .. } => *get_col_span,
            _ => None,
        };
        let (kind, section_count) = match self.blueprint {
            SliverBlueprint::Box { extent_px } => (
                SliverKind::Box {
                    extent: Px16::from_f32_item(extent_px),
                },
                None,
            ),
            SliverBlueprint::StickyHeader {
                extent_px,
                mode,
                level,
                section_sliver_count,
            } => (
                SliverKind::StickyHeader {
                    extent: Px16::from_f32_item(extent_px),
                    mode,
                    level,
                },
                section_sliver_count,
            ),
            SliverBlueprint::List {
                item_count,
                item_size_estimate,
                fixed_item_size,
                gap,
                padding_start,
                padding_end,
            } => {
                let est = Px16::from_f32_item(fixed_item_size.unwrap_or(item_size_estimate));
                let sizes = SizeModel::with_config(
                    item_count,
                    SizeModelConfig {
                        initial_estimate: est,
                        ..SizeModelConfig::default()
                    },
                );
                let layout = LinearLayout::new(LinearLayoutConfig {
                    axis,
                    direction,
                    positioning: PositioningMode::PositionedCanvas,
                    gap_px16: Px16::from_f32(gap),
                    padding_start_px16: Px16::from_f32(padding_start),
                    padding_end_px16: Px16::from_f32(padding_end),
                });
                (SliverKind::Linear { layout, sizes }, None)
            }
            SliverBlueprint::Grid {
                item_count,
                columns,
                item_size_estimate,
                fixed_item_size,
                main_gap,
                cross_gap,
                padding_start,
                padding_end,
                cross_padding_start,
                cross_padding_end,
            } => {
                let est = Px16::from_f32_item(fixed_item_size.unwrap_or(item_size_estimate));
                let sizes = SizeModel::with_config(
                    item_count,
                    SizeModelConfig {
                        initial_estimate: est,
                        ..SizeModelConfig::default()
                    },
                );
                let cfg = GridLayoutConfig {
                    axis,
                    direction,
                    positioning: PositioningMode::PositionedCanvas,
                    columns,
                    main_gap_px16: Px16::from_f32(main_gap),
                    cross_gap_px16: Px16::from_f32(cross_gap),
                    padding_start_px16: Px16::from_f32(padding_start),
                    padding_end_px16: Px16::from_f32(padding_end),
                    cross_padding_start_px16: Px16::from_f32(cross_padding_start),
                    cross_padding_end_px16: Px16::from_f32(cross_padding_end),
                };
                let mut layout = GridLayout::synced(cfg, &sizes, viewport_cross_px16);
                if let Some(cb) = col_span_cb {
                    let p = crate::view::engine::types::CallbackSpanProvider { cb };
                    layout.set_spans_from_provider(&p, &sizes);
                }
                (SliverKind::Grid { layout, sizes }, None)
            }
            SliverBlueprint::Masonry {
                item_count,
                columns,
                placement,
                item_size_estimate,
                fixed_item_size,
                main_gap,
                cross_gap,
                padding_start,
                padding_end,
                cross_padding_start,
                cross_padding_end,
            } => {
                let est = Px16::from_f32_item(fixed_item_size.unwrap_or(item_size_estimate));
                let sizes = SizeModel::with_config(
                    item_count,
                    SizeModelConfig {
                        initial_estimate: est,
                        ..SizeModelConfig::default()
                    },
                );
                let cfg = MasonryLayoutConfig {
                    axis,
                    direction,
                    columns,
                    placement,
                    main_gap_px16: Px16::from_f32(main_gap),
                    cross_gap_px16: Px16::from_f32(cross_gap),
                    padding_start_px16: Px16::from_f32(padding_start),
                    padding_end_px16: Px16::from_f32(padding_end),
                    cross_padding_start_px16: Px16::from_f32(cross_padding_start),
                    cross_padding_end_px16: Px16::from_f32(cross_padding_end),
                };
                let mut layout = MasonryLayout::synced(cfg, &sizes, viewport_cross_px16);
                if let Some(cb) = col_span_cb {
                    let p = crate::view::engine::types::CallbackSpanProvider { cb };
                    layout.set_spans_from_provider(&p, &sizes);
                }
                (SliverKind::Masonry { layout, sizes }, None)
            }
            SliverBlueprint::Custom {
                item_count,
                item_size_estimate,
                fixed_item_size,
                mut layout,
            } => {
                let est = Px16::from_f32_item(fixed_item_size.unwrap_or(item_size_estimate));
                let sizes = SizeModel::with_config(
                    item_count,
                    SizeModelConfig {
                        initial_estimate: est,
                        ..SizeModelConfig::default()
                    },
                );
                layout.sync_sizes(&sizes);
                (SliverKind::Custom { layout, sizes }, None)
            }
        };
        (key, kind, section_count, render)
    }
}
