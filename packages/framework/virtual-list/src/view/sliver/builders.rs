//! Fluent builders for item-bearing slivers ([`SliverListBuilder`], [`SliverGridBuilder`],
//! [`SliverMasonryBuilder`], and [`SliverCustomBuilder`]).

use nativeview_reactive::Callback;
use nativeview_view::AnyView;

use crate::estimator::{ItemKey, ItemType};
use crate::layout::{GridColumns, MasonryPlacement, VirtualLayout};
use crate::view::sliver::descriptors::{Sliver, SliverBlueprint, SliverRenderSpec};

#[inline]
fn col_span_callback(
    f: impl Fn(usize, usize) -> usize + 'static,
) -> Option<Callback<(usize, usize), usize>> {
    Some(Callback::new(move |(i, cols)| f(i, cols)))
}

/// Fluent builder for a [`crate::SliverKind::Linear`] sliver.
pub struct SliverListBuilder {
    pub(crate) key: ItemKey,
    pub(crate) item_count: usize,
    pub(crate) item_size_estimate: f32,
    pub(crate) fixed_item_size: Option<f32>,
    pub(crate) gap: f32,
    pub(crate) padding_start: f32,
    pub(crate) padding_end: f32,
    pub(crate) get_key: Option<Callback<usize, ItemKey>>,
    pub(crate) render_placeholder: Option<Callback<usize, AnyView>>,
    pub(crate) get_item_type: Option<Callback<usize, ItemType>>,
}

impl SliverListBuilder {
    /// Sets initial estimated main-axis item extent in logical pixels.
    pub fn item_size_estimate(mut self, px: f32) -> Self {
        self.item_size_estimate = px;
        self
    }

    /// Sets a fixed main-axis size for all items, skipping per-item `.on_resize` feedback.
    pub fn fixed_item_size(mut self, px: f32) -> Self {
        self.fixed_item_size = Some(px);
        self
    }

    /// Sets inter-item spacing in logical pixels.
    pub fn gap(mut self, px: f32) -> Self {
        self.gap = px;
        self
    }

    /// Sets leading sliver padding in logical pixels.
    pub fn padding_start(mut self, px: f32) -> Self {
        self.padding_start = px;
        self
    }

    /// Sets trailing sliver padding in logical pixels.
    pub fn padding_end(mut self, px: f32) -> Self {
        self.padding_end = px;
        self
    }

    /// Sets a custom stable key resolver `(index) -> ItemKey`.
    pub fn get_key(mut self, f: impl Fn(usize) -> ItemKey + 'static) -> Self {
        self.get_key = Some(Callback::new(f));
        self
    }

    /// Sets a custom item archetype resolver `(index) -> ItemType`.
    pub fn get_item_type(mut self, f: impl Fn(usize) -> ItemType + 'static) -> Self {
        self.get_item_type = Some(Callback::new(f));
        self
    }

    /// Sets the placeholder of an item for [`crate::RowContent::Placeholder`].
    pub fn render_placeholder(mut self, render: impl Fn(usize) -> AnyView + 'static) -> Self {
        self.render_placeholder = Some(Callback::new(render));
        self
    }

    /// Finalizes the list sliver with its item renderer.
    pub fn render_item(self, render: impl Fn(usize) -> AnyView + 'static) -> Sliver {
        Sliver {
            key: self.key,
            blueprint: SliverBlueprint::List {
                item_count: self.item_count,
                item_size_estimate: self.item_size_estimate,
                fixed_item_size: self.fixed_item_size,
                gap: self.gap,
                padding_start: self.padding_start,
                padding_end: self.padding_end,
            },
            render: SliverRenderSpec::Items {
                render_item: Some(Callback::new(render)),
                render_placeholder: self.render_placeholder,
                get_key: self.get_key,
                get_item_type: self.get_item_type,
                get_col_span: None,
                fixed_item_size: self.fixed_item_size,
            },
        }
    }
}

/// Fluent builder for a [`crate::SliverKind::Grid`] sliver.
pub struct SliverGridBuilder {
    pub(crate) key: ItemKey,
    pub(crate) item_count: usize,
    pub(crate) columns: GridColumns,
    pub(crate) item_size_estimate: f32,
    pub(crate) fixed_item_size: Option<f32>,
    pub(crate) main_gap: f32,
    pub(crate) cross_gap: f32,
    pub(crate) padding_start: f32,
    pub(crate) padding_end: f32,
    pub(crate) cross_padding_start: f32,
    pub(crate) cross_padding_end: f32,
    pub(crate) get_key: Option<Callback<usize, ItemKey>>,
    pub(crate) render_placeholder: Option<Callback<usize, AnyView>>,
    pub(crate) get_item_type: Option<Callback<usize, ItemType>>,
    pub(crate) get_col_span: Option<Callback<(usize, usize), usize>>,
}

impl SliverGridBuilder {
    /// Sets initial estimated row height in logical pixels.
    pub fn item_size_estimate(mut self, px: f32) -> Self {
        self.item_size_estimate = px;
        self
    }

    /// Sets a fixed main-axis size for all grid items, skipping `.on_layout` feedback.
    pub fn fixed_item_size(mut self, px: f32) -> Self {
        self.fixed_item_size = Some(px);
        self
    }

    /// Sets spacing between consecutive rows in logical pixels.
    pub fn main_gap(mut self, px: f32) -> Self {
        self.main_gap = px;
        self
    }

    /// Sets spacing between adjacent columns in logical pixels.
    pub fn cross_gap(mut self, px: f32) -> Self {
        self.cross_gap = px;
        self
    }

    /// Sets leading main-axis padding in logical pixels.
    pub fn padding_start(mut self, px: f32) -> Self {
        self.padding_start = px;
        self
    }

    /// Sets trailing main-axis padding in logical pixels.
    pub fn padding_end(mut self, px: f32) -> Self {
        self.padding_end = px;
        self
    }

    /// Sets leading cross-axis padding in logical pixels.
    pub fn cross_padding_start(mut self, px: f32) -> Self {
        self.cross_padding_start = px;
        self
    }

    /// Sets trailing cross-axis padding in logical pixels.
    pub fn cross_padding_end(mut self, px: f32) -> Self {
        self.cross_padding_end = px;
        self
    }

    /// Sets a per-item column span resolver `(index, active_columns) -> span`.
    pub fn get_col_span(mut self, f: impl Fn(usize, usize) -> usize + 'static) -> Self {
        self.get_col_span = col_span_callback(f);
        self
    }

    /// Sets a custom stable key resolver `(index) -> ItemKey`.
    pub fn get_key(mut self, f: impl Fn(usize) -> ItemKey + 'static) -> Self {
        self.get_key = Some(Callback::new(f));
        self
    }

    /// Sets a custom item archetype resolver `(index) -> ItemType`.
    pub fn get_item_type(mut self, f: impl Fn(usize) -> ItemType + 'static) -> Self {
        self.get_item_type = Some(Callback::new(f));
        self
    }

    /// Sets the placeholder of an item for [`crate::RowContent::Placeholder`].
    pub fn render_placeholder(mut self, render: impl Fn(usize) -> AnyView + 'static) -> Self {
        self.render_placeholder = Some(Callback::new(render));
        self
    }

    /// Finalizes the grid sliver with its item renderer.
    pub fn render_item(self, render: impl Fn(usize) -> AnyView + 'static) -> Sliver {
        Sliver {
            key: self.key,
            blueprint: SliverBlueprint::Grid {
                item_count: self.item_count,
                columns: self.columns,
                item_size_estimate: self.item_size_estimate,
                fixed_item_size: self.fixed_item_size,
                main_gap: self.main_gap,
                cross_gap: self.cross_gap,
                padding_start: self.padding_start,
                padding_end: self.padding_end,
                cross_padding_start: self.cross_padding_start,
                cross_padding_end: self.cross_padding_end,
            },
            render: SliverRenderSpec::Items {
                render_item: Some(Callback::new(render)),
                render_placeholder: self.render_placeholder,
                get_key: self.get_key,
                get_item_type: self.get_item_type,
                get_col_span: self.get_col_span,
                fixed_item_size: self.fixed_item_size,
            },
        }
    }
}

/// Fluent builder for a [`crate::SliverKind::Masonry`] sliver.
pub struct SliverMasonryBuilder {
    pub(crate) key: ItemKey,
    pub(crate) item_count: usize,
    pub(crate) columns: GridColumns,
    pub(crate) placement: MasonryPlacement,
    pub(crate) item_size_estimate: f32,
    pub(crate) fixed_item_size: Option<f32>,
    pub(crate) main_gap: f32,
    pub(crate) cross_gap: f32,
    pub(crate) padding_start: f32,
    pub(crate) padding_end: f32,
    pub(crate) cross_padding_start: f32,
    pub(crate) cross_padding_end: f32,
    pub(crate) get_key: Option<Callback<usize, ItemKey>>,
    pub(crate) render_placeholder: Option<Callback<usize, AnyView>>,
    pub(crate) get_item_type: Option<Callback<usize, ItemType>>,
    pub(crate) get_col_span: Option<Callback<(usize, usize), usize>>,
}

impl SliverMasonryBuilder {
    /// Sets column placement policy (`ShortestColumn` or `Sequential`).
    pub fn placement(mut self, placement: MasonryPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Sets initial estimated item height in logical pixels.
    pub fn item_size_estimate(mut self, px: f32) -> Self {
        self.item_size_estimate = px;
        self
    }

    /// Sets a fixed main-axis size for all masonry items, skipping `.on_layout` feedback.
    pub fn fixed_item_size(mut self, px: f32) -> Self {
        self.fixed_item_size = Some(px);
        self
    }

    /// Sets spacing between consecutive items in a column.
    pub fn main_gap(mut self, px: f32) -> Self {
        self.main_gap = px;
        self
    }

    /// Sets spacing between adjacent columns.
    pub fn cross_gap(mut self, px: f32) -> Self {
        self.cross_gap = px;
        self
    }

    /// Sets leading main-axis padding.
    pub fn padding_start(mut self, px: f32) -> Self {
        self.padding_start = px;
        self
    }

    /// Sets trailing main-axis padding.
    pub fn padding_end(mut self, px: f32) -> Self {
        self.padding_end = px;
        self
    }

    /// Sets leading cross-axis padding.
    pub fn cross_padding_start(mut self, px: f32) -> Self {
        self.cross_padding_start = px;
        self
    }

    /// Sets trailing cross-axis padding.
    pub fn cross_padding_end(mut self, px: f32) -> Self {
        self.cross_padding_end = px;
        self
    }

    /// Sets a per-item column span resolver `(index, active_columns) -> span`.
    pub fn get_col_span(mut self, f: impl Fn(usize, usize) -> usize + 'static) -> Self {
        self.get_col_span = col_span_callback(f);
        self
    }

    /// Sets a custom stable key resolver `(index) -> ItemKey`.
    pub fn get_key(mut self, f: impl Fn(usize) -> ItemKey + 'static) -> Self {
        self.get_key = Some(Callback::new(f));
        self
    }

    /// Sets a custom item archetype resolver `(index) -> ItemType`.
    pub fn get_item_type(mut self, f: impl Fn(usize) -> ItemType + 'static) -> Self {
        self.get_item_type = Some(Callback::new(f));
        self
    }

    /// Sets the placeholder of an item for [`crate::RowContent::Placeholder`].
    pub fn render_placeholder(mut self, render: impl Fn(usize) -> AnyView + 'static) -> Self {
        self.render_placeholder = Some(Callback::new(render));
        self
    }

    /// Finalizes the masonry sliver with its item renderer.
    pub fn render_item(self, render: impl Fn(usize) -> AnyView + 'static) -> Sliver {
        Sliver {
            key: self.key,
            blueprint: SliverBlueprint::Masonry {
                item_count: self.item_count,
                columns: self.columns,
                placement: self.placement,
                item_size_estimate: self.item_size_estimate,
                fixed_item_size: self.fixed_item_size,
                main_gap: self.main_gap,
                cross_gap: self.cross_gap,
                padding_start: self.padding_start,
                padding_end: self.padding_end,
                cross_padding_start: self.cross_padding_start,
                cross_padding_end: self.cross_padding_end,
            },
            render: SliverRenderSpec::Items {
                render_item: Some(Callback::new(render)),
                render_placeholder: self.render_placeholder,
                get_key: self.get_key,
                get_item_type: self.get_item_type,
                get_col_span: self.get_col_span,
                fixed_item_size: self.fixed_item_size,
            },
        }
    }
}

/// Fluent builder for a [`crate::SliverKind::Custom`] sliver.
pub struct SliverCustomBuilder {
    pub(crate) key: ItemKey,
    pub(crate) item_count: usize,
    pub(crate) item_size_estimate: f32,
    pub(crate) fixed_item_size: Option<f32>,
    pub(crate) layout: Box<dyn VirtualLayout>,
    pub(crate) get_key: Option<Callback<usize, ItemKey>>,
    pub(crate) render_placeholder: Option<Callback<usize, AnyView>>,
    pub(crate) get_item_type: Option<Callback<usize, ItemType>>,
}

impl SliverCustomBuilder {
    /// Sets initial estimated main-axis item extent.
    pub fn item_size_estimate(mut self, px: f32) -> Self {
        self.item_size_estimate = px;
        self
    }

    /// Sets a fixed main-axis size for all items, skipping `.on_layout` feedback.
    pub fn fixed_item_size(mut self, px: f32) -> Self {
        self.fixed_item_size = Some(px);
        self
    }

    /// Sets a custom stable key resolver `(index) -> ItemKey`.
    pub fn get_key(mut self, f: impl Fn(usize) -> ItemKey + 'static) -> Self {
        self.get_key = Some(Callback::new(f));
        self
    }

    /// Sets a custom item archetype resolver `(index) -> ItemType`.
    pub fn get_item_type(mut self, f: impl Fn(usize) -> ItemType + 'static) -> Self {
        self.get_item_type = Some(Callback::new(f));
        self
    }

    /// Sets the placeholder of an item for [`crate::RowContent::Placeholder`].
    pub fn render_placeholder(mut self, render: impl Fn(usize) -> AnyView + 'static) -> Self {
        self.render_placeholder = Some(Callback::new(render));
        self
    }

    /// Finalizes the custom sliver with its item renderer.
    pub fn render_item(self, render: impl Fn(usize) -> AnyView + 'static) -> Sliver {
        Sliver {
            key: self.key,
            blueprint: SliverBlueprint::Custom {
                item_count: self.item_count,
                item_size_estimate: self.item_size_estimate,
                fixed_item_size: self.fixed_item_size,
                layout: self.layout,
            },
            render: SliverRenderSpec::Items {
                render_item: Some(Callback::new(render)),
                render_placeholder: self.render_placeholder,
                get_key: self.get_key,
                get_item_type: self.get_item_type,
                get_col_span: None,
                fixed_item_size: self.fixed_item_size,
            },
        }
    }
}
