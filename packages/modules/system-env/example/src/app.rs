//! Interactive `view!` UI for the standalone `nativeview-system-env` showcase.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{use_direct_event, use_direct_host};
use nativeview_reactive::{create_effect, try_use_context, untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_system_env::{
    decode_system_env_locale_changed, decode_system_env_theme_changed, MemorySystemEnv,
    TextDirection, EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, AppBrand, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider,
};
use nativeview_view::{component, view, AnyView, View};

use crate::actions::{apply_locale_preset, apply_theme_preset, refresh_from_direct_host};
use crate::state::{
    color_scheme_label, contrast_label, direction_label, format_accent_hex, format_scale_metrics,
    resolve_showcase_appearance, MemorySystemEnvHandle, SystemEnvShowcaseState, LOCALE_PRESETS,
    THEME_PRESETS,
};

/// Root interactive `view!` component resolving optional [`MemorySystemEnvHandle`] from reactive
/// context (present on desktop preview; absent on Web so live browser `WebSystemEnv` is queried).
#[component]
pub fn SystemEnvShowcaseApp() -> impl View {
    let memory = try_use_context::<MemorySystemEnvHandle>().map(|h| h.arc());
    system_env_showcase_with_memory(memory)
}

/// Builds the interactive System Env showcase wired to `DirectSystemEnvClient`, optionally
/// exposing desktop [`MemorySystemEnv`] live mutation presets when `memory` is `Some`.
pub fn system_env_showcase_with_memory(memory: Option<Arc<MemorySystemEnv>>) -> impl View {
    let host = use_direct_host();
    let state = LocalSignal::new(SystemEnvShowcaseState::default());

    let host_hydrate = host.clone();
    create_effect(move || {
        let _rev = host_hydrate.binding_revision();
        untrack(|| {
            if host_hydrate.peek_env().is_some() {
                refresh_from_direct_host(&host_hydrate, state, "Host Bound");
            }
        });
    });

    use_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        move |payload| {
            let mut cur = state.peek();
            match decode_system_env_theme_changed(payload) {
                Ok(ev) => {
                    cur.raw_theme = Some(ev.snapshot);
                    cur.event_updates = cur.event_updates.saturating_add(1);
                    cur.last_op = "Theme Event".to_owned();
                    cur.status_line = "Status: OK".to_owned();
                    cur.has_error = false;
                }
                Err(err) => {
                    cur.last_op = "Theme Event Error".to_owned();
                    cur.status_line = format!("Status: decode theme event failed ({err})");
                    cur.has_error = true;
                }
            }
            state.set(cur);
        },
    );

    use_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_LOCALE_CHANGED,
        move |payload| {
            let mut cur = state.peek();
            match decode_system_env_locale_changed(payload) {
                Ok(ev) => {
                    cur.locale = Some(ev.locale);
                    cur.event_updates = cur.event_updates.saturating_add(1);
                    cur.last_op = "Locale Event".to_owned();
                    cur.status_line = "Status: OK".to_owned();
                    cur.has_error = false;
                }
                Err(err) => {
                    cur.last_op = "Locale Event Error".to_owned();
                    cur.status_line = format!("Status: decode locale event failed ({err})");
                    cur.has_error = true;
                }
            }
            state.set(cur);
        },
    );

    let desktop_preset_card: Option<AnyView> = memory.map(|mem| {
        let theme_buttons: Vec<AnyView> = THEME_PRESETS
            .into_iter()
            .map(|preset| {
                let m = Arc::clone(&mem);
                let h = host.clone();
                AnyView::new(view! {
                    Button(
                        test_id: preset.test_id,
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        on_press: move |()| apply_theme_preset(m.as_ref(), &h, state, preset),
                    ) {
                        Text(preset.label)
                    }
                })
            })
            .collect();

        let locale_buttons: Vec<AnyView> = LOCALE_PRESETS
            .into_iter()
            .map(|preset| {
                let m = Arc::clone(&mem);
                let h = host.clone();
                AnyView::new(view! {
                    Button(
                        test_id: preset.test_id,
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| apply_locale_preset(m.as_ref(), &h, state, preset),
                    ) {
                        Text(preset.label)
                    }
                })
            })
            .collect();

        AnyView::new(view! {
            Node(
                test_id: "desktop-mutation-controls",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .padding(12.0)
                        .gap(8.0)
                        .radius(12.0)
                        .border(1.0, theme.border.default)
                        .bg(theme.surface.raised)
                },
            ) {
                Text(
                    "Desktop Preview Live Mutations (MemorySystemEnv -> DirectSystemEnvClient)",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.primary)
                            .font_size(13.0)
                    },
                )
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    {theme_buttons}
                }
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    {locale_buttons}
                }
            }
        })
    });

    let h_refresh = host;

    view! {
        ThemeProvider(theme: move || {
            let appearance = resolve_showcase_appearance(state.get().raw_theme);
            ThemeConfig::new(AppBrand::Default).resolve(appearance)
        }) {
            Node(
                test_id: "system-env-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(760.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(theme.surface.base)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView System Env Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(18.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-scheme",
                            variant: BadgeVariant::Accent,
                            label: move || match state.get().raw_theme {
                                Some(raw) => format!("Scheme: {}", color_scheme_label(raw.color_scheme)),
                                None => "Scheme: (none)".to_owned(),
                            },
                        )
                        Badge(
                            test_id: "badge-direction",
                            variant: move || match state.get().locale {
                                Some(loc) if loc.text_direction == TextDirection::Rtl => BadgeVariant::Success,
                                _ => BadgeVariant::Neutral,
                            },
                            label: move || match state.get().locale {
                                Some(loc) => format!("Dir: {}", direction_label(loc.text_direction)),
                                None => "Dir: (none)".to_owned(),
                            },
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: move || {
                                if state.get().has_error {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || state.get().last_op,
                        )
                    }
                }

                Text(
                    "Live system appearance, accessibility, scale, and locale telemetry via DirectSystemEnvClient (NV_MOD_SYSTEM_ENV_SERVICE_ID = 0x0014).",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(12.0)
                    },
                )

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::row()
                            .width_pct(100.0)
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0)
                            .padding(12.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Button(
                        test_id: "action-refresh",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        on_press: move |()| refresh_from_direct_host(&h_refresh, state, "Refreshed"),
                    ) {
                        Text("Refresh Direct-FFI Snapshot")
                    }
                    Text(
                        move || format!("Push Events Received: {}", state.get().event_updates),
                        test_id: "env-events-count",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                }

                {desktop_preset_card}

                Node(
                    test_id: "system-env-inspector-card",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Text(
                        move || match state.get().raw_theme {
                            Some(raw) => format!(
                                "Theme: {} | Contrast: {}",
                                color_scheme_label(raw.color_scheme),
                                contrast_label(raw.contrast)
                            ),
                            None => "Theme: (unbound)".to_owned(),
                        },
                        test_id: "env-theme-scheme",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(14.0)
                        },
                    )
                    Text(
                        move || match state.get().raw_theme {
                            Some(raw) => format!(
                                "Accessibility: reduced_motion={} | reduced_transparency={}",
                                raw.reduced_motion, raw.reduced_transparency
                            ),
                            None => "Accessibility: (unbound)".to_owned(),
                        },
                        test_id: "env-theme-a11y",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || match state.get().raw_theme {
                            Some(raw) => format!("Accent RGBA: {}", format_accent_hex(raw.accent_rgba)),
                            None => "Accent RGBA: (unbound)".to_owned(),
                        },
                        test_id: "env-theme-accent",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || match state.get().raw_theme {
                            Some(raw) => format_scale_metrics(raw),
                            None => "Scale: (unbound)".to_owned(),
                        },
                        test_id: "env-theme-scale",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || match state.get().locale {
                            Some(loc) => format!(
                                "Locale: tag={} | lang={} | region={}",
                                loc.tag,
                                loc.language,
                                if loc.region.is_empty() { "(none)" } else { &loc.region }
                            ),
                            None => "Locale: (unbound)".to_owned(),
                        },
                        test_id: "env-locale-tag",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Text(
                        move || match state.get().locale {
                            Some(loc) => format!(
                                "Formatting: direction={} | clock={}",
                                direction_label(loc.text_direction),
                                if loc.uses_24h_clock { "24h" } else { "12h" }
                            ),
                            None => "Formatting: (unbound)".to_owned(),
                        },
                        test_id: "env-locale-dir",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || match state.get().locale {
                            Some(loc) => format!("Timezone: {}", loc.timezone),
                            None => "Timezone: (unbound)".to_owned(),
                        },
                        test_id: "env-locale-tz",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || state.get().status_line,
                        test_id: "env-status-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(11.0)
                        },
                    )
                }
            }
        }
    }
}
