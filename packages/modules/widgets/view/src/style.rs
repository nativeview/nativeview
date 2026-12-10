//! Fluent `nv.widget.style` [`Modifier`] and `&mut Transaction` writer (`widget_style()`).
//!
//! Attaches `nv.widget.style` directly onto any `nativeview-view` [`nativeview_view::Node`] or
//! [`nativeview_view::LeafNode`] via `.with(widget_style().accentable().container_relative_shape())`
//! with zero wrapper views. The builder only wraps the generated [`WidgetStyleValue`] (whose flag
//! builders live in `nativeview-widgets`) so it can implement [`Modifier`].

use nativeview_store::{NodeId, Transaction};
use nativeview_view::{table_value, IntoProp, Modifier, MountCx};
use nativeview_widgets::{
    ImageAccentMode, WidgetAnimCurve, WidgetContentTransition, WidgetPresenceTransition,
    WidgetStyleValue,
};

/// Fluent builder for `nv.widget.style` implementing [`Modifier`] directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WidgetStyleBuilder {
    value: WidgetStyleValue,
}

/// Starts a fluent [`WidgetStyleBuilder`] for attaching `nv.widget.style` onto any
/// `nativeview-view` node via `.with(widget_style()...)` without wrapper views.
#[inline]
pub fn widget_style() -> WidgetStyleBuilder {
    WidgetStyleBuilder::default()
}

impl WidgetStyleBuilder {
    /// Marks this node accentable in iOS 18+ tinted/accented widget modes.
    #[inline]
    pub const fn accentable(self) -> Self {
        self.accentable_if(true)
    }

    /// Conditionally sets the `WIDGET_STYLE_ACCENTABLE` bit.
    #[inline]
    pub const fn accentable_if(mut self, enabled: bool) -> Self {
        self.value = self.value.accentable(enabled);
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
        self.value = self.value.privacy_sensitive(enabled);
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
        self.value = self.value.container_relative_shape(enabled);
        self
    }

    /// Enables fixed-width tabular digits (`.monospacedDigit()`) for counters and timers.
    #[inline]
    pub const fn monospaced_digit(self) -> Self {
        self.monospaced_digit_if(true)
    }

    /// Conditionally sets the `WIDGET_STYLE_MONOSPACED_DIGIT` bit.
    #[inline]
    pub const fn monospaced_digit_if(mut self, enabled: bool) -> Self {
        self.value = self.value.monospaced_digit(enabled);
        self
    }

    /// Sets the tinted/accented image rendering mode.
    #[inline]
    pub const fn image_accent_mode(mut self, mode: ImageAccentMode) -> Self {
        self.value = self.value.image_accent_mode(mode);
        self
    }

    /// Sets the WidgetKit content morphing transition hint.
    #[inline]
    pub const fn content_transition(mut self, transition: WidgetContentTransition) -> Self {
        self.value = self.value.content_transition(transition);
        self
    }

    /// Sets the WidgetKit insertion/removal presence transition hint.
    #[inline]
    pub const fn presence_transition(mut self, transition: WidgetPresenceTransition) -> Self {
        self.value = self.value.presence_transition(transition);
        self
    }

    /// Sets the state animation duration in milliseconds (`0` = platform default; clamped `<= 2000` ms).
    #[inline]
    pub const fn anim_duration_ms(mut self, ms: u16) -> Self {
        self.value = self.value.anim_duration_ms(ms);
        self
    }

    /// Sets the state animation timing curve hint.
    #[inline]
    pub const fn anim_curve(mut self, curve: WidgetAnimCurve) -> Self {
        self.value = self.value.anim_curve(curve);
        self
    }

    /// Attaches an explicit stable structural identity key (`0` clears it).
    #[inline]
    pub const fn key_u64(mut self, key: u64) -> Self {
        self.value = self.value.node_key(key);
        self
    }

    /// Attaches a deterministic `xxh64` structural identity key derived from `key`.
    #[inline]
    pub const fn key_str(self, key: &str) -> Self {
        self.key_u64(nativeview_widgets::hash::xxh64(key.as_bytes(), 0))
    }

    /// Extracts the built [`WidgetStyleValue`].
    #[inline]
    pub const fn into_value(self) -> WidgetStyleValue {
        self.value
    }

    /// Writes `nv.widget.style` directly onto `node` inside an open `NodeStore` [`Transaction`].
    #[inline]
    pub fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.value.write(tx, node);
    }
}

impl From<WidgetStyleValue> for WidgetStyleBuilder {
    #[inline]
    fn from(value: WidgetStyleValue) -> Self {
        Self { value }
    }
}

impl From<WidgetStyleBuilder> for WidgetStyleValue {
    #[inline]
    fn from(builder: WidgetStyleBuilder) -> Self {
        builder.value
    }
}

impl Modifier for WidgetStyleBuilder {
    #[inline]
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        self.write_to(&mut cx.tx, node);
    }
}

/// Reactive or static [`Modifier`] writing `nv.widget.style` from any `IntoProp<WidgetStyleValue>`.
#[inline]
pub fn widget_style_modifier<M>(value: impl IntoProp<WidgetStyleValue, M>) -> impl Modifier {
    table_value(value)
}
