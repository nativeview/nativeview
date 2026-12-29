//! Shared, theme-aware NativeView DevTools UI components (`devtools` feature).
//!
//! Built purely on core [`Node`], [`Text`], and [`TypedStyle`] (zero dependency on
//! `nativeview-ui`), so any capability module (`router`, `query`, `http`, `storage`, `shader`,
//! etc.) or application crate can build DevTools panels visually consistent with built-in tabs in
//! both dark and light mode—or mix freely with completely custom NativeView views.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};

use crate::{AnyView, IntoAnyView, Node, Text, View};

/// Semantic dark/light DevTools palette shared across built-in tabs and runtime plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DtPalette {
    /// True when the active DevTools theme is dark.
    pub dark: bool,
    /// Outer panel background.
    pub bg: ColorRgba,
    /// Secondary card / section / toolbar background.
    pub bg_subtle: ColorRgba,
    /// Elevated interactive pill / chip background.
    pub bg_elevated: ColorRgba,
    /// Selected row highlight.
    pub bg_selected: ColorRgba,
    /// Hairline border color.
    pub border: ColorRgba,
    /// Primary text color.
    pub text: ColorRgba,
    /// Muted secondary text color.
    pub text_muted: ColorRgba,
    /// Primary accent highlight.
    pub accent: ColorRgba,
    /// Foreground text on [`Self::accent`].
    pub accent_fg: ColorRgba,
    /// Positive / active / success tint.
    pub success: ColorRgba,
    /// Success badge background.
    pub success_bg: ColorRgba,
    /// Warning accent.
    pub warn: ColorRgba,
    /// Warning badge background.
    pub warn_bg: ColorRgba,
    /// Error accent.
    pub error: ColorRgba,
    /// Error badge background.
    pub error_bg: ColorRgba,
    /// Monospace tag / key highlight.
    pub tag: ColorRgba,
}

impl DtPalette {
    /// Returns the dark or light DevTools palette matching `dark_mode`.
    #[inline]
    pub const fn for_mode(dark_mode: bool) -> Self {
        if dark_mode { Self::DARK } else { Self::LIGHT }
    }

    /// Standard DevTools dark palette.
    pub const DARK: Self = Self {
        dark: true,
        bg: ColorRgba::rgb(15, 23, 42),
        bg_subtle: ColorRgba::rgb(23, 33, 54),
        bg_elevated: ColorRgba::rgb(30, 41, 59),
        bg_selected: ColorRgba::rgba(56, 139, 253, 56),
        border: ColorRgba::rgb(51, 65, 85),
        text: ColorRgba::rgb(241, 245, 249),
        text_muted: ColorRgba::rgb(148, 163, 184),
        accent: ColorRgba::rgb(37, 99, 235),
        accent_fg: ColorRgba::WHITE,
        success: ColorRgba::rgb(52, 211, 153),
        success_bg: ColorRgba::rgba(16, 185, 129, 44),
        warn: ColorRgba::rgb(251, 191, 36),
        warn_bg: ColorRgba::rgba(245, 158, 11, 44),
        error: ColorRgba::rgb(248, 113, 113),
        error_bg: ColorRgba::rgba(239, 68, 68, 44),
        tag: ColorRgba::rgb(125, 211, 252),
    };

    /// Standard DevTools light palette.
    pub const LIGHT: Self = Self {
        dark: false,
        bg: ColorRgba::rgb(248, 250, 252),
        bg_subtle: ColorRgba::rgb(241, 245, 249),
        bg_elevated: ColorRgba::rgb(255, 255, 255),
        bg_selected: ColorRgba::rgba(37, 99, 235, 34),
        border: ColorRgba::rgb(203, 213, 225),
        text: ColorRgba::rgb(15, 23, 42),
        text_muted: ColorRgba::rgb(100, 116, 139),
        accent: ColorRgba::rgb(29, 78, 216),
        accent_fg: ColorRgba::WHITE,
        success: ColorRgba::rgb(4, 120, 87),
        success_bg: ColorRgba::rgba(16, 185, 129, 32),
        warn: ColorRgba::rgb(180, 83, 9),
        warn_bg: ColorRgba::rgba(245, 158, 11, 36),
        error: ColorRgba::rgb(185, 28, 28),
        error_bg: ColorRgba::rgba(239, 68, 68, 28),
        tag: ColorRgba::rgb(3, 105, 161),
    };
}

/// Full-height scrollable vertical column pane for a DevTools plugin tab.
pub fn dt_scroll_pane(
    pal: impl Fn() -> DtPalette + Copy + 'static,
    children: Vec<AnyView>,
) -> impl View {
    let mut node = Node::new().style(move || {
        let p = pal();
        TypedStyle::new()
            .flex_col()
            .flex_grow(1.0)
            .flex_shrink(1.0)
            .flex_basis_px(0.0)
            .min_height_px(0.0)
            .min_width_px(0.0)
            .width_pct(100.0)
            .overflow_y(Overflow::Auto)
            .padding(10.0)
            .gap(8.0)
            .bg(p.bg)
            .text_color(p.text)
            .font_size(11.0)
    });
    for child in children {
        node = node.child(child);
    }
    node
}

/// Compact wrapping horizontal toolbar row for plugin actions and filter chips.
pub fn dt_toolbar(
    pal: impl Fn() -> DtPalette + Copy + 'static,
    children: Vec<AnyView>,
) -> impl View {
    let mut node = Node::new().style(move || {
        let p = pal();
        TypedStyle::new()
            .flex_row()
            .flex_wrap(FlexWrap::Wrap)
            .flex_shrink(0.0)
            .align_items(FlexAlign::Center)
            .gap(6.0)
            .padding_xy(8.0, 6.0)
            .border_radius(6.0)
            .border_width(1.0)
            .border_color(p.border)
            .bg(p.bg_subtle)
    });
    for child in children {
        node = node.child(child);
    }
    node
}

/// Bordered titled card section grouping related rows or controls inside a DevTools plugin.
pub fn dt_section(
    title: impl Into<String>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    children: Vec<AnyView>,
) -> impl View {
    let heading = title.into();
    let mut body = Node::new().style(TypedStyle::new().flex_col().gap(4.0).padding(8.0));
    for child in children {
        body = body.child(child);
    }
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .flex_shrink(0.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
                .overflow(Overflow::Hidden)
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .padding_xy(8.0, 5.0)
                        .bg(p.bg_elevated)
                        .text_color(p.text_muted)
                        .font_size(11.0)
                        .font_weight(600)
                })
                .child(Text(heading)),
        )
        .child(body)
}

/// Interactive pill chip / toggle button with explicit `(pad_x, pad_y)` padding.
pub fn dt_chip_padded(
    test_id: impl Into<String>,
    label: impl Into<String>,
    active: impl Fn() -> bool + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    pad_x: f32,
    pad_y: f32,
    on_press: impl Fn() + 'static,
) -> AnyView {
    let tid = test_id.into();
    let text = label.into();
    Node::new()
        .test_id(tid)
        .style(move || {
            let p = pal();
            let on = active();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .padding_xy(pad_x, pad_y)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(if on { p.accent } else { p.border })
                .bg(if on { p.accent } else { p.bg_elevated })
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .text_color(if on { p.accent_fg } else { p.text })
                .font_size(11.0)
                .font_weight(if on { 600 } else { 500 })
        })
        .on_press(move |_| on_press())
        .child(Text(text))
        .into_any_view()
}

/// Interactive pill chip / toggle button matching DevTools toolbar styling.
pub fn dt_chip(
    test_id: impl Into<String>,
    label: impl Into<String>,
    active: impl Fn() -> bool + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    dt_chip_padded(test_id, label, active, pal, 8.0, 4.0, on_press)
}

/// Clickable action button with a fixed non-toggle label.
pub fn dt_button(
    test_id: impl Into<String>,
    label: impl Into<String>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    dt_chip(test_id, label, || false, pal, on_press)
}

/// Compact colored status badge pill (e.g. `"200 OK"`, `"STALE"`, `"ACTIVE"`).
pub fn dt_badge(label: impl Into<String>, fg: ColorRgba, bg: ColorRgba) -> AnyView {
    let text = label.into();
    Node::new()
        .style(
            TypedStyle::new()
                .flex_shrink(0.0)
                .padding_xy(6.0, 2.0)
                .border_radius(4.0)
                .bg(bg)
                .text_color(fg)
                .font_size(10.0)
                .font_weight(600),
        )
        .child(Text(text))
        .into_any_view()
}

/// Two-column key/value readout row (key on the left, value on the right).
pub fn dt_kv(
    key: impl Into<String>,
    value: impl Into<String>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let k = key.into();
    let v = value.into();
    Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(4.0, 2.0),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .text_color(p.tag)
                        .font_size(11.0)
                        .font_weight(500)
                })
                .child(Text(k)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().text_color(p.text).font_size(11.0)
                })
                .child(Text(v)),
        )
        .into_any_view()
}

/// Muted empty-state message inside a section or tab.
pub fn dt_empty(
    message: impl Into<String>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let msg = message.into();
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .padding_xy(6.0, 8.0)
                .text_color(p.text_muted)
                .font_size(11.0)
        })
        .child(Text(msg))
        .into_any_view()
}

/// Compact wrapping horizontal row grouping interactive chips, badges, or controls.
pub fn dt_row(children: Vec<AnyView>) -> AnyView {
    let mut node = Node::new().style(
        TypedStyle::new()
            .flex_row()
            .flex_wrap(FlexWrap::Wrap)
            .align_items(FlexAlign::Center)
            .gap(6.0),
    );
    for child in children {
        node = node.child(child);
    }
    node.into_any_view()
}

/// Reactive two-column key/value readout row (static key on the left, live value on the right).
pub fn dt_kv_reactive(
    key: impl Into<String>,
    value: impl Fn() -> String + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let k = key.into();
    Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(4.0, 2.0),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .text_color(p.tag)
                        .font_size(11.0)
                        .font_weight(500)
                })
                .child(Text(k)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().text_color(p.text).font_size(11.0)
                })
                .child(Text(value)),
        )
        .into_any_view()
}

/// Reactive colored status badge pill whose text and `(fg, bg)` colors update live.
pub fn dt_badge_reactive(
    label: impl Fn() -> String + 'static,
    colors: impl Fn() -> (ColorRgba, ColorRgba) + 'static,
) -> AnyView {
    Node::new()
        .style(move || {
            let (fg, bg) = colors();
            TypedStyle::new()
                .flex_shrink(0.0)
                .padding_xy(6.0, 2.0)
                .border_radius(4.0)
                .bg(bg)
                .text_color(fg)
                .font_size(10.0)
                .font_weight(600)
        })
        .child(Text(label))
        .into_any_view()
}

/// Interactive filter/toggle chip button whose active state and palette update live.
pub fn dt_chip_reactive(
    test_id: String,
    label: String,
    active: impl Fn() -> bool + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    dt_chip(test_id, label, active, pal, on_press)
}

/// Formats a byte count into a compact human-readable DevTools label (`B`, `KiB`, `MiB`).
#[must_use]
pub fn dt_format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Formats a microsecond duration into a compact human-readable DevTools label (`us`, `ms`).
#[must_use]
pub fn dt_format_duration_us(us: u64) -> String {
    if us < 1000 {
        format!("{us} us")
    } else {
        format!("{:.2} ms", us as f64 / 1000.0)
    }
}

/// Compact reactive muted label line for secondary status readouts inside a section.
pub fn dt_label(
    text: impl Fn() -> String + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .padding_xy(4.0, 2.0)
                .text_color(p.text_muted)
                .font_size(10.0)
        })
        .child(Text(text))
        .into_any_view()
}

/// `(label_fn, colors_fn)` pair describing one reactive summary pill in [`dt_summary_bar`].
pub type DtPillSpec<S> = (fn(&S) -> String, fn(DtPalette) -> (ColorRgba, ColorRgba));

/// Builds a reactive DevTools summary toolbar from a fixed stack array of `(label, colors)` pill
/// specs sharing one `Arc<S>` state handle and a revision trigger `rev`.
pub fn dt_summary_bar<S: 'static, const N: usize>(
    state: std::sync::Arc<S>,
    rev: impl Fn() -> u64 + Copy + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    pills: [DtPillSpec<S>; N],
) -> AnyView {
    let children = pills
        .into_iter()
        .map(|(fmt_label, pick_colors)| {
            let st = std::sync::Arc::clone(&state);
            dt_badge_reactive(
                move || {
                    let _ = rev();
                    fmt_label(&st)
                },
                move || pick_colors(pal()),
            )
        })
        .collect();
    dt_toolbar(pal, children).into_any_view()
}

/// Builds a standard DevTools recorder snapshot [`nativeview_engine::devtools::PluginValue::Map`]
/// directly from plugin-specific stack fields plus common fault, count, capacity, and entry fields
/// without intermediate `Vec` allocations or cloning stored entries.
pub fn dt_recorder_snapshot<E, const N: usize>(
    extra_fields: [(&'static str, nativeview_engine::devtools::PluginValue); N],
    offline: bool,
    force_status: Option<u16>,
    capacity: usize,
    entries: &std::collections::VecDeque<E>,
    is_error: impl Fn(&E) -> bool,
    to_value: impl Fn(&E) -> nativeview_engine::devtools::PluginValue,
) -> nativeview_engine::devtools::PluginValue {
    use nativeview_engine::devtools::PluginValue;
    let total = entries.len();
    let error_count = entries.iter().filter(|e| is_error(e)).count();
    let common = [
        ("offline", PluginValue::Bool(offline)),
        (
            "force_status",
            force_status.map_or(PluginValue::Null, |c| PluginValue::Int(i64::from(c))),
        ),
        ("total", PluginValue::Int(total as i64)),
        (
            "ok_count",
            PluginValue::Int(total.saturating_sub(error_count) as i64),
        ),
        ("error_count", PluginValue::Int(error_count as i64)),
        ("capacity", PluginValue::Int(capacity as i64)),
        ("entries", PluginValue::list(entries.iter().map(to_value))),
    ];
    PluginValue::map(extra_fields.into_iter().chain(common))
}
