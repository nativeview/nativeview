//! Fluent builders for item-bearing slivers ([`SliverListBuilder`], [`SliverGridBuilder`],
//! [`SliverMasonryBuilder`], and [`SliverCustomBuilder`]).

use nativeview_reactive::Callback;
use nativeview_view::AnyView;

use crate::estimator::{ItemKey, ItemType};
use crate::layout::{GridColumns, MasonryPlacement, VirtualLayout};
use crate::view::sliver::descriptors::{
    MultiColumnSliverSpec, Sliver, SliverBlueprint, SliverRenderSpec,
};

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

/// Shared state and finalization root for [`SliverGridBuilder`] and [`SliverMasonryBuilder`].
pub(crate) struct MultiColumnBuilderCore {
    key: ItemKey,
    spec: MultiColumnSliverSpec,
    get_key: Option<Callback<usize, ItemKey>>,
    render_placeholder: Option<Callback<usize, AnyView>>,
    get_item_type: Option<Callback<usize, ItemType>>,
    get_col_span: Option<Callback<(usize, usize), usize>>,
}

impl MultiColumnBuilderCore {
    fn new(key: ItemKey, item_count: usize, columns: GridColumns, item_size_estimate: f32) -> Self {
        Self {
            key,
            spec: MultiColumnSliverSpec {
                item_count,
                columns,
                item_size_estimate,
                fixed_item_size: None,
                main_gap: 0.0,
                cross_gap: 0.0,
                padding_start: 0.0,
                padding_end: 0.0,
                cross_padding_start: 0.0,
                cross_padding_end: 0.0,
            },
            get_key: None,
            render_placeholder: None,
            get_item_type: None,
            get_col_span: None,
        }
    }

    fn into_sliver(
        self,
        placement: Option<MasonryPlacement>,
        render: impl Fn(usize) -> AnyView + 'static,
    ) -> Sliver {
        let fixed_item_size = self.spec.fixed_item_size;
        Sliver {
            key: self.key,
            blueprint: SliverBlueprint::MultiColumn {
                spec: self.spec,
                placement,
            },
            render: SliverRenderSpec::Items {
                render_item: Some(Callback::new(render)),
                render_placeholder: self.render_placeholder,
                get_key: self.get_key,
                get_item_type: self.get_item_type,
                get_col_span: self.get_col_span,
                fixed_item_size,
            },
        }
    }
}

macro_rules! impl_multi_column_sliver_builder_methods {
    ($Builder:ty) => {
        impl $Builder {
            /// Sets initial estimated item/row extent in logical pixels.
            pub fn item_size_estimate(mut self, px: f32) -> Self {
                self.core.spec.item_size_estimate = px;
                self
            }

            /// Sets a fixed main-axis size for all items, skipping `.on_layout` feedback.
            pub fn fixed_item_size(mut self, px: f32) -> Self {
                self.core.spec.fixed_item_size = Some(px);
                self
            }

            /// Sets spacing between consecutive rows/items along the main axis in logical pixels.
            pub fn main_gap(mut self, px: f32) -> Self {
                self.core.spec.main_gap = px;
                self
            }

            /// Sets spacing between adjacent columns along the cross axis in logical pixels.
            pub fn cross_gap(mut self, px: f32) -> Self {
                self.core.spec.cross_gap = px;
                self
            }

            /// Sets leading main-axis padding in logical pixels.
            pub fn padding_start(mut self, px: f32) -> Self {
                self.core.spec.padding_start = px;
                self
            }

            /// Sets trailing main-axis padding in logical pixels.
            pub fn padding_end(mut self, px: f32) -> Self {
                self.core.spec.padding_end = px;
                self
            }

            /// Sets leading cross-axis padding in logical pixels.
            pub fn cross_padding_start(mut self, px: f32) -> Self {
                self.core.spec.cross_padding_start = px;
                self
            }

            /// Sets trailing cross-axis padding in logical pixels.
            pub fn cross_padding_end(mut self, px: f32) -> Self {
                self.core.spec.cross_padding_end = px;
                self
            }

            /// Sets a per-item column span resolver `(index, active_columns) -> span`.
            pub fn get_col_span(mut self, f: impl Fn(usize, usize) -> usize + 'static) -> Self {
                self.core.get_col_span = col_span_callback(f);
                self
            }

            /// Sets a custom stable key resolver `(index) -> ItemKey`.
            pub fn get_key(mut self, f: impl Fn(usize) -> ItemKey + 'static) -> Self {
                self.core.get_key = Some(Callback::new(f));
                self
            }

            /// Sets a custom item archetype resolver `(index) -> ItemType`.
            pub fn get_item_type(mut self, f: impl Fn(usize) -> ItemType + 'static) -> Self {
                self.core.get_item_type = Some(Callback::new(f));
                self
            }

            /// Sets the placeholder of an item for [`crate::RowContent::Placeholder`].
            pub fn render_placeholder(mut self, render: impl Fn(usize) -> AnyView + 'static) -> Self {
                self.core.render_placeholder = Some(Callback::new(render));
                self
            }
        }
    };
}

/// Fluent builder for a [`crate::SliverKind::Grid`] sliver.
pub struct SliverGridBuilder {
    core: MultiColumnBuilderCore,
}

impl_multi_column_sliver_builder_methods!(SliverGridBuilder);

impl SliverGridBuilder {
    pub(crate) fn new(
        key: ItemKey,
        item_count: usize,
        columns: GridColumns,
        item_size_estimate: f32,
    ) -> Self {
        Self {
            core: MultiColumnBuilderCore::new(key, item_count, columns, item_size_estimate),
        }
    }

    /// Finalizes the grid sliver with its item renderer.
    pub fn render_item(self, render: impl Fn(usize) -> AnyView + 'static) -> Sliver {
        self.core.into_sliver(None, render)
    }
}

/// Fluent builder for a [`crate::SliverKind::Masonry`] sliver.
pub struct SliverMasonryBuilder {
    core: MultiColumnBuilderCore,
    placement: MasonryPlacement,
}

impl_multi_column_sliver_builder_methods!(SliverMasonryBuilder);

impl SliverMasonryBuilder {
    pub(crate) fn new(
        key: ItemKey,
        item_count: usize,
        columns: GridColumns,
        placement: MasonryPlacement,
        item_size_estimate: f32,
    ) -> Self {
        Self {
            core: MultiColumnBuilderCore::new(key, item_count, columns, item_size_estimate),
            placement,
        }
    }

    /// Sets column placement policy (`ShortestColumn` or `Sequential`).
    pub fn placement(mut self, placement: MasonryPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Finalizes the masonry sliver with its item renderer.
    pub fn render_item(self, render: impl Fn(usize) -> AnyView + 'static) -> Sliver {
        self.core.into_sliver(Some(self.placement), render)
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
