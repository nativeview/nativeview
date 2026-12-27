//! Themed cross-platform indicator & live-time display primitives: `Gauge`, `Progress`, and
//! `DateText`.

#[cfg(feature = "date-text")]
use std::borrow::Cow;

#[cfg(feature = "date-text")]
pub use nativeview_date_text::{DateTextMode, RelativeTimestampStyle};
#[cfg(feature = "date-text")]
use nativeview_date_text::DateTextValue;
#[cfg(feature = "gauge")]
pub use nativeview_gauge::GaugeStyle;
#[cfg(feature = "progress")]
pub use nativeview_progress::ProgressValue;
#[cfg(feature = "date-text")]
use nativeview_style::TypedStyle;
#[cfg(feature = "date-text")]
use nativeview_tables::tables::TextAlign;
#[cfg(feature = "date-text")]
use nativeview_view::{
    component, table_value, LeafNode, ModifierList, OptProp, OptTextProp, Prop, View,
};

#[cfg(feature = "gauge")]
pub use crate::components::primitives::gauge::Gauge;
#[cfg(feature = "progress")]
pub use crate::components::primitives::progress::{NativeProgress, Progress};
#[cfg(feature = "date-text")]
use crate::surface::{SurfaceStyleExt, TypedTextStyle};
#[cfg(feature = "date-text")]
use crate::theme::{cached_theme_style, ui_preset_key, use_theme};

/// Live OS-native timer, bounded countdown, relative duration, or wall-clock date/time text
/// (`nv.date_text`).
#[cfg(feature = "date-text")]
#[component]
pub fn DateText(
    #[prop(default = 0)] start_epoch_s: Prop<i64>,
    #[prop(default = 0)] target_epoch_s: Prop<i64>,
    #[prop(default)] mode: Prop<DateTextMode>,
    #[prop(default)] relative_style: Prop<RelativeTimestampStyle>,
    #[prop(default)] fallback: OptTextProp,
    #[prop(default)] time_zone: OptTextProp,
    #[prop(default)] locale: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let start_copy = start_epoch_s.into_copy();
    let target_copy = target_epoch_s.into_copy();
    let mode_copy = mode.into_copy();
    let relative_style_copy = relative_style.into_copy();
    let fallback_copy = fallback.into_copy();
    let time_zone_copy = time_zone.into_copy();
    let locale_copy = locale.into_copy();
    let nv_style = nv_style.into_copy();

    let row_prop = Prop::Derived(Box::new(move || DateTextValue {
        start_epoch_s: start_copy.get(),
        target_epoch_s: target_copy.get(),
        mode: mode_copy.get(),
        relative_style: relative_style_copy.get(),
        fallback: fallback_copy.get().map(Cow::into_owned).unwrap_or_default(),
        time_zone: time_zone_copy.get().map(Cow::into_owned).unwrap_or_default(),
        locale: locale_copy.get().map(Cow::into_owned).unwrap_or_default(),
    }));

    LeafNode::new()
        .test_id(test_id)
        .with(table_value::<DateTextValue, _>(row_prop))
        .class(move || {
            let theme = use_theme();
            cached_theme_style(&theme, ui_preset_key("nv.ui.date_text", 0), |theme| {
                TypedStyle::new()
                    .min_width_px(0.0)
                    .line_height_ratio(theme.typography.body.line_height)
                    .text_style(TypedTextStyle {
                        color: theme.text.primary,
                        font_size: theme.typography.body.size,
                        font_weight: 400,
                        text_align: TextAlign::Start,
                        opacity: 1.0,
                    })
            })
        })
        .style_opt(nv_style)
        .with(with)
}
