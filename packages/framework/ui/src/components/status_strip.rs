//! Compact inline health and metric strip primitives: [`StatusStrip`] and [`Sparkline`].

use std::borrow::Cow;

use nativeview_abi::{
    ColorRgba, Dimension, FlexAlign, FlexDirection, FlexJustify, InteractionEvent,
};
use nativeview_reactive::{Callback, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_view::{
    AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, View, component,
};

use crate::components::actions::is_activation_key;
use crate::components::interactive::InteractionProps;
use crate::theme::{Theme, use_theme};

/// Health or availability level for one [`StatusBucket`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatusLevel {
    /// Operational / healthy bucket (`theme.status.success`).
    Ok,
    /// Degraded / warning bucket (`theme.status.warning`).
    Degraded,
    /// Failing / error bucket (`theme.status.danger`).
    Error,
    /// Unknown or missing data bucket (`theme.border.strong`).
    #[default]
    Unknown,
    /// Pending or in-progress bucket (`theme.status.info`).
    Pending,
}

impl StatusLevel {
    /// Human-readable status label used for accessible descriptions and inspection readouts.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ok => "Ok",
            Self::Degraded => "Degraded",
            Self::Error => "Error",
            Self::Unknown => "Unknown",
            Self::Pending => "Pending",
        }
    }

    /// Resolves the WCAG 1.4.11 bar indicator color strictly from [`Theme`] tokens.
    #[inline]
    pub const fn fill_color(self, theme: &Theme) -> ColorRgba {
        match self {
            Self::Ok => theme.status.success.text,
            Self::Degraded => theme.status.warning.text,
            Self::Error => theme.status.danger.text,
            Self::Unknown => theme.border.strong,
            Self::Pending => theme.status.info.text,
        }
    }

    /// Resolves the readable semantic text color on a surface for this status level.
    #[inline]
    pub const fn text_color(self, theme: &Theme) -> ColorRgba {
        match self {
            Self::Unknown => theme.text.secondary,
            other => other.fill_color(theme),
        }
    }
}

/// One bucket entry displayed as an equal-width bar inside [`StatusStrip`].
#[derive(Debug, Clone, PartialEq)]
pub struct StatusBucket {
    /// Human-readable label for this bucket (for example a time window or check name).
    pub label: String,
    /// Health level governing the bar's semantic theme color.
    pub level: StatusLevel,
    /// Optional detail string revealed when hovering, focusing, or selecting the bucket.
    pub detail: Option<String>,
    /// Optional numeric metric associated with this bucket.
    pub value: Option<f32>,
}

impl StatusBucket {
    /// Creates a [`StatusBucket`] with a label and [`StatusLevel`].
    #[must_use]
    pub fn new(label: impl Into<String>, level: StatusLevel) -> Self {
        Self {
            label: label.into(),
            level,
            detail: None,
            value: None,
        }
    }

    /// Attaches an optional inspection detail string.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Attaches an optional numeric metric value.
    #[must_use]
    pub const fn with_value(mut self, value: f32) -> Self {
        self.value = Some(value);
        self
    }

    /// Formats an accessible description for this single bucket.
    pub fn accessible_description(&self) -> String {
        match (&self.detail, self.value) {
            (Some(detail), Some(val)) => {
                format!(
                    "{}: {} ({detail}, {val:.2})",
                    self.label,
                    self.level.label()
                )
            }
            (Some(detail), None) => format!("{}: {} ({detail})", self.label, self.level.label()),
            (None, Some(val)) => format!("{}: {} ({val:.2})", self.label, self.level.label()),
            (None, None) => format!("{}: {}", self.label, self.level.label()),
        }
    }
}

/// Aggregate counts across a slice of [`StatusBucket`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusStripSummary {
    /// Total bucket count.
    pub total: usize,
    /// Number of [`StatusLevel::Ok`] buckets.
    pub ok: usize,
    /// Number of [`StatusLevel::Degraded`] buckets.
    pub degraded: usize,
    /// Number of [`StatusLevel::Error`] buckets.
    pub error: usize,
    /// Number of [`StatusLevel::Unknown`] buckets.
    pub unknown: usize,
    /// Number of [`StatusLevel::Pending`] buckets.
    pub pending: usize,
}

impl StatusStripSummary {
    /// Computes aggregate counts for `buckets`.
    pub fn from_buckets(buckets: &[StatusBucket]) -> Self {
        let mut s = Self {
            total: buckets.len(),
            ..Self::default()
        };
        for b in buckets {
            match b.level {
                StatusLevel::Ok => s.ok += 1,
                StatusLevel::Degraded => s.degraded += 1,
                StatusLevel::Error => s.error += 1,
                StatusLevel::Unknown => s.unknown += 1,
                StatusLevel::Pending => s.pending += 1,
            }
        }
        s
    }

    /// Formats a concise aggregate `aria-label` summarizing the strip.
    pub fn accessible_label(&self) -> String {
        if self.total == 0 {
            return "Status strip: empty".to_owned();
        }
        let mut parts = Vec::with_capacity(5);
        if self.ok > 0 {
            parts.push(format!("{} ok", self.ok));
        }
        if self.degraded > 0 {
            parts.push(format!("{} degraded", self.degraded));
        }
        if self.error > 0 {
            parts.push(format!("{} error", self.error));
        }
        if self.pending > 0 {
            parts.push(format!("{} pending", self.pending));
        }
        if self.unknown > 0 {
            parts.push(format!("{} unknown", self.unknown));
        }
        format!(
            "Status strip: {} ({} buckets)",
            parts.join(", "),
            self.total
        )
    }
}

/// Inline N-bucket health/uptime strip with equal-width theme-derived bars, hover/focus active
/// bucket inspection, selection callback, and an accessible aggregate `aria-label`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn StatusStrip(
    /// Ordered status buckets rendered left-to-right as equal-width bars.
    #[prop(default)]
    buckets: Prop<Vec<StatusBucket>>,
    /// Optional controlled active/selected bucket index.
    #[prop(default)]
    selected_index: OptProp<Option<usize>>,
    /// Minimum bar height in logical px (default `20.0`).
    #[prop(default = 20.0)]
    bar_height: Prop<f32>,
    /// Render an inline readout beneath the strip for the hovered/focused/selected bucket.
    #[prop(default = true)]
    show_detail: Prop<bool>,
    /// Optional accessible label overriding the computed aggregate summary label.
    #[prop(default)]
    aria_label: OptTextProp,
    /// Invoked when the user clicks or activates a bucket via keyboard.
    #[prop(optional, strip_option, into)]
    on_select: Option<Callback<(usize, StatusBucket)>>,
    /// Invoked when hover/focus enters (`Some`) or leaves (`None`) a bucket.
    #[prop(optional, strip_option, into)]
    on_hover: Option<Callback<Option<(usize, StatusBucket)>>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let buckets_copy = buckets.into_copy();
    let selected_copy = selected_index.into_copy();
    let bar_height_copy = bar_height.into_copy();
    let show_detail_copy = show_detail.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let inspected = LocalSignal::new(None::<usize>);
    let local_selected = LocalSignal::new(None::<usize>);

    let effective_active = move || -> Option<usize> {
        let len = buckets_copy.get().len();
        inspected
            .get()
            .or_else(|| selected_copy.get().flatten())
            .or_else(|| local_selected.get())
            .filter(|&i| i < len)
    };

    let strip_aria = OptTextProp::Derived(Box::new(move || {
        let custom = aria_label_copy.get();
        if custom.is_some() {
            return custom;
        }
        let summary = StatusStripSummary::from_buckets(&buckets_copy.get());
        Some(Cow::Owned(summary.accessible_label()))
    }));

    let indexed = move || {
        buckets_copy
            .get()
            .into_iter()
            .enumerate()
            .collect::<Vec<(usize, StatusBucket)>>()
    };

    let bars = For::new(
        indexed,
        |(idx, _): &(usize, StatusBucket)| *idx,
        move |entry_sig: ReadSignal<(usize, StatusBucket)>| {
            let idx = entry_sig.get().0;
            let activate = move || {
                let (i, bucket) = entry_sig.get();
                local_selected.set(Some(i));
                if let Some(cb) = on_select {
                    let _ = cb.try_call((i, bucket));
                }
            };

            Node::new()
                .test_id(format!("status-bucket-{idx}"))
                .data_slot("status-strip-bucket")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(move || entry_sig.get().1.accessible_description()),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |_| activate())
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let key = cx.event().key();
                    let len = buckets_copy.get().len();
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        activate();
                    } else if key == "ArrowRight" && idx + 1 < len {
                        cx.stop_propagation();
                        inspected.set(Some(idx + 1));
                    } else if key == "ArrowLeft" && idx > 0 {
                        cx.stop_propagation();
                        inspected.set(Some(idx - 1));
                    } else if key == "Home" && len > 0 {
                        cx.stop_propagation();
                        inspected.set(Some(0));
                    } else if key == "End" && len > 0 {
                        cx.stop_propagation();
                        inspected.set(Some(len - 1));
                    }
                })
                .on_pointer(InteractionEvent::PointerEnter, move |_| {
                    let (i, bucket) = entry_sig.get();
                    inspected.set(Some(i));
                    if let Some(cb) = on_hover {
                        let _ = cb.try_call(Some((i, bucket)));
                    }
                })
                .on_pointer(InteractionEvent::PointerLeave, move |_| {
                    if inspected.peek() == Some(idx) {
                        inspected.set(None);
                    }
                    if let Some(cb) = on_hover {
                        let _ = cb.try_call(None);
                    }
                })
                .on_focus(move |_| {
                    let (i, bucket) = entry_sig.get();
                    inspected.set(Some(i));
                    if let Some(cb) = on_hover {
                        let _ = cb.try_call(Some((i, bucket)));
                    }
                })
                .on_blur(move |_| {
                    if inspected.peek() == Some(idx) {
                        inspected.set(None);
                    }
                    if let Some(cb) = on_hover {
                        let _ = cb.try_call(None);
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let (_, bucket) = entry_sig.get();
                    let is_active = effective_active() == Some(idx);
                    let h = bar_height_copy.get().max(6.0);
                    let border = if is_active {
                        t.border.focus
                    } else {
                        ColorRgba::TRANSPARENT
                    };
                    let fill = bucket.level.fill_color(&t);
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_basis(Dimension::Points(0.0))
                        .min_width_px(3.0)
                        .min_height_px(h)
                        .radius(t.radius.sm * 0.5)
                        .bg(fill)
                        .border(1.0, border)
                        .cursor(CursorKind::Pointer)
                        .on_focus_visible_with(|p| {
                            p.outline(2.0, t.border.focus).outline_offset(2.0)
                        })
                })
        },
    );

    let detail_readout = Show::new(
        move || show_detail_copy.get() && effective_active().is_some(),
        move || {
            Node::new()
                .test_id("status-strip-detail")
                .data_slot("status-strip-detail")
                .aria(AriaProps::new().role(AriaRole::Status))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(t.spacing.sm)
                        .padding_xy(t.spacing.xs, 2.0)
                        .font_size(t.typography.caption.size)
                })
                .child(
                    Text(move || {
                        let list = buckets_copy.get();
                        effective_active()
                            .and_then(|i| list.get(i))
                            .map_or_else(String::new, StatusBucket::accessible_description)
                    })
                    .style(move || {
                        let t = use_theme();
                        let list = buckets_copy.get();
                        let fg = effective_active()
                            .and_then(|i| list.get(i))
                            .map_or(t.text.secondary, |b| b.level.text_color(&t));
                        TypedStyle::new()
                            .color(fg)
                            .font_size(t.typography.caption.size)
                    }),
                )
        },
    );

    Node::new()
        .test_id(test_id)
        .data_slot("status-strip")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Group).label(strip_aria))
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.xs)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(
            Node::new()
                .data_slot("status-strip-bars")
                .style(
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .gap(2.0),
                )
                .child(bars),
        )
        .child(detail_readout)
}

/// What the color of a [`Sparkline`] says about its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SparklineTone {
    /// Nothing in particular.
    #[default]
    Neutral,
    /// They are what people look at now.
    Accent,
    /// They are good.
    Success,
    /// They need attention.
    Warning,
    /// They are bad.
    Danger,
    /// They are for information.
    Info,
}

impl SparklineTone {
    /// The color of the bars. It stands out from the surface as much as WCAG 1.4.11 asks for.
    #[must_use]
    pub const fn fill_color(self, theme: &Theme) -> ColorRgba {
        let tone = match self {
            Self::Neutral => return theme.border.strong,
            Self::Accent => theme.status.accent,
            Self::Success => theme.status.success,
            Self::Warning => theme.status.warning,
            Self::Danger => theme.status.danger,
            Self::Info => theme.status.info,
        };
        tone.text
    }
}

/// Normalizes raw `f32` series values into `[0.0, 1.0]` bar heights, sanitizing non-finite values
/// (`NaN`/`Infinity`) to `0.0`.
pub fn normalize_sparkline_values(values: &[f32]) -> Vec<f32> {
    if values.is_empty() {
        return Vec::new();
    }
    let finite: Vec<f32> = values
        .iter()
        .map(|&v| if v.is_finite() { v } else { 0.0 })
        .collect();
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for &v in &finite {
        if v < min_v {
            min_v = v;
        }
        if v > max_v {
            max_v = v;
        }
    }
    let span = max_v - min_v;
    if span <= f32::EPSILON {
        let flat = if max_v > 0.0 { 0.5 } else { 0.0 };
        return vec![flat; finite.len()];
    }
    finite
        .into_iter()
        .map(|v| ((v - min_v) / span).clamp(0.0, 1.0))
        .collect()
}

/// Compact inline series strip rendering normalized bar heights from `f32` values using theme
/// accent or status tones, suited for dense table rows and cards.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Sparkline(
    /// Numeric series values normalized to `[0.0, 1.0]`.
    #[prop(default)]
    values: Prop<Vec<f32>>,
    /// Semantic tone for bar fills (default `Accent`).
    #[prop(default = SparklineTone::Accent)]
    tone: Prop<SparklineTone>,
    /// Target maximum bar height in logical px (default `24.0`).
    #[prop(default = 24.0)]
    height: Prop<f32>,
    /// Minimum visible bar height in logical px (default `2.0`).
    #[prop(default = 2.0)]
    min_bar_height: Prop<f32>,
    /// Optional accessible label overriding the computed series summary.
    #[prop(default)]
    aria_label: OptTextProp,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let values_copy = values.into_copy();
    let tone_copy = tone.into_copy();
    let height_copy = height.into_copy();
    let min_bar_copy = min_bar_height.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let spark_aria = OptTextProp::Derived(Box::new(move || {
        let custom = aria_label_copy.get();
        if custom.is_some() {
            return custom;
        }
        let raw = values_copy.get();
        if raw.is_empty() {
            return Some(Cow::Borrowed("Sparkline: empty"));
        }
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        for &v in &raw {
            if v.is_finite() {
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
        }
        if !min_v.is_finite() {
            min_v = 0.0;
            max_v = 0.0;
        }
        Some(Cow::Owned(format!(
            "Sparkline: {} points, min {min_v:.2}, max {max_v:.2}",
            raw.len()
        )))
    }));

    let bars = For::new(
        move || {
            normalize_sparkline_values(&values_copy.get())
                .into_iter()
                .enumerate()
                .collect::<Vec<(usize, f32)>>()
        },
        |(idx, _): &(usize, f32)| *idx,
        move |entry_sig: ReadSignal<(usize, f32)>| {
            let idx = entry_sig.get().0;
            Node::new()
                .test_id(format!("sparkline-bar-{idx}"))
                .data_slot("sparkline-bar")
                .style(move || {
                    let t = use_theme();
                    let norm = entry_sig.get().1;
                    let max_h = height_copy.get().max(6.0);
                    let min_h = min_bar_copy.get().clamp(1.0, max_h);
                    let h = min_h + norm * (max_h - min_h);
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_basis(Dimension::Points(0.0))
                        .min_width_px(2.0)
                        .min_height_px(h)
                        .radius(t.radius.sm * 0.5)
                        .bg(tone_copy.get().fill_color(&t))
                })
        },
    );

    Node::new()
        .test_id(test_id)
        .data_slot("sparkline")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Image).label(spark_aria))
        .style(move || {
            let max_h = height_copy.get().max(6.0);
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::FlexEnd)
                .min_height_px(max_h)
                .gap(1.5)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(bars)
}
