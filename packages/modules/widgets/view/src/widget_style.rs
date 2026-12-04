//! Fluent `nv.widget.style` [`Modifier`] and `&mut Transaction` writer (`widget_style()`).
//!
//! Attaches `nv.widget.style` directly onto any `nativeview-view` [`nativeview_view::Node`] or
//! [`nativeview_view::LeafNode`] via `.with(widget_style().accentable().container_relative_shape())`
//! with zero wrapper views and zero `TableAttr` overhead.

use nativeview_store::{NodeId, Transaction};
use nativeview_view::{table_effect, IntoProp, Modifier, MountCx};
use nativeview_widgets::{ImageAccentMode, WidgetStyleRow};

/// Fluent builder for `nv.widget.style` implementing [`Modifier`] directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WidgetStyleBuilder {
    row: WidgetStyleRow,
}

/// Starts a fluent [`WidgetStyleBuilder`] for attaching `nv.widget.style` onto any
/// `nativeview-view` node via `.with(widget_style()...)` without wrapper views.
#[inline]
pub const fn widget_style() -> WidgetStyleBuilder {
    WidgetStyleBuilder::new()
}

impl WidgetStyleBuilder {
    /// Creates an empty builder with default [`WidgetStyleRow`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            row: WidgetStyleRow::new(),
        }
    }

    /// Creates a builder seeded from an existing [`WidgetStyleRow`].
    #[inline]
    pub const fn from_row(row: WidgetStyleRow) -> Self {
        Self { row }
    }

    /// Marks this node accentable in iOS 18+ tinted/accented widget modes.
    #[inline]
    pub const fn accentable(self) -> Self {
        self.accentable_if(true)
    }

    /// Conditionally sets the `WIDGET_STYLE_ACCENTABLE` bit.
    #[inline]
    pub const fn accentable_if(mut self, enabled: bool) -> Self {
        self.row = self.row.accentable(enabled);
        self
    }

    /// Marks this node privacy-sensitive (redacted on locked Lock Screens).
    #[inline]
    pub const fn privacy_sensitive(self) -> Self {
        self.privacy_sensitive_if(true)
    }

    /// Conditionally sets the `WIDGET_STYLE_PRIVACY_SENSITIVE` bit.
    #[inline]
    pub const fn privacy_sensitive_if(mut self, enabled: bool) -> Self {
        self.row = self.row.privacy_sensitive(enabled);
        self
    }

    /// Opts this node into OS container-relative corner rounding.
    #[inline]
    pub const fn container_relative_shape(self) -> Self {
        self.container_relative_shape_if(true)
    }

    /// Conditionally sets the `WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE` bit.
    #[inline]
    pub const fn container_relative_shape_if(mut self, enabled: bool) -> Self {
        self.row = self.row.container_relative_shape(enabled);
        self
    }

    /// Sets the tinted/accented image rendering mode.
    #[inline]
    pub const fn image_accent_mode(mut self, mode: ImageAccentMode) -> Self {
        self.row = self.row.image_accent_mode(mode);
        self
    }

    /// Extracts the built [`WidgetStyleRow`].
    #[inline]
    pub const fn into_row(self) -> WidgetStyleRow {
        self.row
    }

    /// Writes `nv.widget.style` directly onto `node` inside an open `NodeStore` [`Transaction`].
    #[inline]
    pub fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        WidgetStyleRow::write(tx, node, &self.row);
    }
}

impl From<WidgetStyleRow> for WidgetStyleBuilder {
    #[inline]
    fn from(row: WidgetStyleRow) -> Self {
        Self { row }
    }
}

impl From<WidgetStyleBuilder> for WidgetStyleRow {
    #[inline]
    fn from(builder: WidgetStyleBuilder) -> Self {
        builder.row
    }
}

impl Modifier for WidgetStyleBuilder {
    #[inline]
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        self.write_to(&mut cx.tx, node);
    }
}

/// Reactive or static [`Modifier`] writing `nv.widget.style` from any `IntoProp<WidgetStyleRow>`.
#[inline]
pub fn widget_style_modifier<M>(row: impl IntoProp<WidgetStyleRow, M>) -> impl Modifier {
    table_effect(row, |tx, node, r| {
        WidgetStyleRow::write(tx, node, r);
    })
}
