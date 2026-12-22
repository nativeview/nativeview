//! Interactive `"theme-studio"` playground embedding `nativeview_ui::ThemeStudio` with live
//! `nv1:...` `ThemePresetCode` encoding, WCAG 2.1 / APCA contrast readouts, and snippet export.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_interop::traits::UiDensity;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Badge, BadgeVariant, PresentationPresetKey, Skin, ThemeMode, ThemePresetCode, ThemeStudio,
    use_theme,
};
use nativeview_view::{Node, Text, View, component};

pub const THEME_STUDIO_SOURCE: &str = r#"use nativeview_interop::traits::UiDensity;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_ui::{
    PresentationPresetKey, Skin, ThemeMode, ThemePresetCode, ThemeStudio,
};
use nativeview_view::{View, component};

#[component]
pub fn ThemeStudioDemo() -> impl View {
    let initial = ThemePresetCode {
        skin: Skin::Precision,
        mode: ThemeMode::System,
        high_contrast: false,
        density: UiDensity::Comfortable,
        radius_px: 8,
        accent: None,
        presentation: PresentationPresetKey::Adaptive,
    };
    let latest_code = LocalSignal::new(initial.encode());

    ThemeStudio::builder()
        .initial(initial)
        .on_change(Callback::new(move |cfg: ThemePresetCode| {
            latest_code.set(cfg.encode());
        }))
        .build()
}"#;

#[component]
pub fn ThemeStudioDemo() -> impl View {
    let initial = ThemePresetCode {
        skin: Skin::Precision,
        mode: ThemeMode::Dark,
        high_contrast: false,
        density: UiDensity::Comfortable,
        radius_px: 8,
        accent: None,
        presentation: PresentationPresetKey::Adaptive,
    };
    let encoded = LocalSignal::new(initial.encode());
    let last_copied = LocalSignal::new(Option::<String>::None);

    Node::new()
        .test_id("pg-theme-studio-root")
        .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(12.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                )
                .child(
                    Badge::new(move || encoded.get())
                        .test_id("pg-theme-studio-code")
                        .variant(BadgeVariant::Accent),
                )
                .child(
                    Text(move || {
                        last_copied
                            .get()
                            .map(|snippet| format!("Copied ({} chars)", snippet.chars().count()))
                            .unwrap_or_else(|| "Select tokens to update nv1:... code".to_owned())
                    })
                    .test_id("pg-theme-studio-copied")
                    .style(move || {
                        TypedStyle::new()
                            .font_size(12.0)
                            .color(use_theme().text.secondary)
                    }),
                ),
        )
        .child(
            ThemeStudio::builder()
                .initial(initial)
                .on_change(Callback::new(move |cfg: ThemePresetCode| {
                    encoded.set(cfg.encode());
                }))
                .on_copy(Callback::new(move |snippet: String| {
                    last_copied.set(Some(snippet));
                }))
                .build(),
        )
}
