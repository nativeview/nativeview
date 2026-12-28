//! `module-system-env`: an invitation that follows the settings of the device.

use nativeview_docs::{DemoPanel, demo_choice, try_use_docs_state};
use nativeview_reactive::{SharedSignal, create_effect, on_cleanup, untrack, use_shared_signal};
use nativeview_system_env::SystemEnvBridge;

use crate::playgrounds::modules::media::media_url;
use crate::playgrounds::source::region;

// region: demo
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_system_env::{ColorScheme, LocaleSnapshot, TextDirection, ThemeSnapshot};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_ui::{Image, ImageSrc, use_theme};
use nativeview_view::{View, component, view};

/// `(title, place)` in the language of the device.
fn invitation(language: &str) -> (&'static str, &'static str) {
    match language {
        "ar" => ("عشاء على الشرفة", "الجمعة"),
        "de" => ("Abendessen auf der Terrasse", "Freitag"),
        "es" => ("Cena en la terraza", "Viernes"),
        "fr" => ("Dîner sur la terrasse", "Vendredi"),
        _ => ("Dinner on the terrace", "Friday"),
    }
}

/// `20:30`, or `8:30 PM` on a device with a 12-hour clock.
fn clock(hour: u32, minute: u32, locale: &LocaleSnapshot) -> String {
    if locale.uses_24h_clock {
        return format!("{hour:02}:{minute:02}");
    }
    let half = match (locale.language.as_str(), hour < 12) {
        ("ar", true) => "ص",
        ("ar", false) => "م",
        (_, true) => "AM",
        (_, false) => "PM",
    };
    format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
}

#[component]
pub fn Invitation(
    theme: LocalSignal<ThemeSnapshot>,
    locale: LocalSignal<LocaleSnapshot>,
    day: String,
    night: String,
) -> impl View {
    let is_dark = move || theme.get().color_scheme == Some(ColorScheme::Dark);

    view! {
        Node(
            test_id: "invitation",
            style: move || TypedStyle::col()
                .width_px(300.0)
                .radius(16.0)
                .overflow_clip()
                .border(1.0, use_theme().border.default)
                .direction(match locale.get().text_direction {
                    TextDirection::Rtl => LayoutDirection::Rtl,
                    TextDirection::Ltr => LayoutDirection::Ltr,
                }),
        ) {
            Image(
                test_id: "invitation-picture",
                src: move || ImageSrc::Url(if is_dark() { night.clone() } else { day.clone() }),
                alt: move || if is_dark() { "A hut under northern lights" } else { "Sand dunes in the morning" },
                nv_style: TypedStyle::new().width_pct(100.0).height_px(150.0),
            )
            Node(style: TypedStyle::col().gap(4.0).padding(16.0)) {
                Text(
                    move || invitation(&locale.get().language).0,
                    test_id: "invitation-title",
                    style: move || TypedStyle::new()
                        .font_size(17.0 * theme.get().font_scale())
                        .font_weight(600)
                        .color(use_theme().text.primary),
                )
                Text(
                    move || {
                        let locale = locale.get();
                        format!("{} · {}", invitation(&locale.language).1, clock(20, 30, &locale))
                    },
                    test_id: "invitation-time",
                    style: move || TypedStyle::new().font_size(15.0).color(use_theme().text.secondary),
                )
                Text(
                    move || locale.get().timezone.replace('_', " "),
                    test_id: "invitation-zone",
                    style: move || TypedStyle::new().font_size(13.0).color(use_theme().text.tertiary),
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("system_env.rs"), "demo")
}

fn locale(tag: &str, timezone: &str, uses_24h_clock: bool, text_direction: TextDirection) -> LocaleSnapshot {
    let (language, region) = tag.split_once('-').unwrap_or((tag, ""));
    LocaleSnapshot {
        tag: tag.to_owned(),
        language: language.to_owned(),
        region: region.to_owned(),
        text_direction,
        uses_24h_clock,
        timezone: timezone.to_owned(),
    }
}

fn scheme(color_scheme: ColorScheme) -> ThemeSnapshot {
    ThemeSnapshot { color_scheme: Some(color_scheme), ..ThemeSnapshot::default() }
}

#[component]
pub fn ModuleSystemEnvDemo() -> impl View {
    const DEVICES: [(u8, &str, &str); 3] = [(0, "yours", "Yours"), (1, "berlin", "Berlin"), (2, "cairo", "Cairo")];
    let device = LocalSignal::new(0u8);

    let docs = try_use_docs_state();
    let env = docs.and_then(|docs| docs.with_untracked(|state| state.host_services.system_env().cloned()));
    let yours = SharedSignal::new((
        env.as_ref().and_then(|env| env.theme_snapshot().ok()).unwrap_or_default(),
        env.as_ref()
            .and_then(|env| env.get_locale().ok())
            .unwrap_or_else(|| locale("en-US", "UTC", false, TextDirection::Ltr)),
    ));
    if let Some(docs) = docs {
        let (on_theme, on_locale) = (yours.clone(), yours.clone());
        let (services, theme_sub, locale_sub) = docs.with_untracked(|state| {
            let services = state.host_services.clone();
            let events = services.typed_events();
            let theme_sub = SystemEnvBridge::subscribe_theme(events, false, move |theme| {
                on_theme.with_mut(|now| now.0 = *theme)
            });
            let locale_sub = SystemEnvBridge::subscribe_locale(events, false, move |locale| {
                on_locale.with_mut(|now| now.1 = locale.clone())
            });
            (services, theme_sub, locale_sub)
        });
        on_cleanup(move || {
            let events = services.typed_events();
            events.unsubscribe(theme_sub);
            events.unsubscribe(locale_sub);
        });
    }

    let now = use_shared_signal(&yours);
    let (theme_now, locale_now) = untrack(|| now.get());
    let (theme, locale_now) = (LocalSignal::new(theme_now), LocalSignal::new(locale_now));
    create_effect(move || {
        let (next_theme, next_locale) = match device.get() {
            1 => (scheme(ColorScheme::Light), locale("de-DE", "Europe/Berlin", true, TextDirection::Ltr)),
            2 => (scheme(ColorScheme::Dark), locale("ar-EG", "Africa/Cairo", false, TextDirection::Rtl)),
            _ => now.get(),
        };
        theme.set(next_theme);
        locale_now.set(next_locale);
    });

    DemoPanel::new("pg-mod-system-env-root")
        .control(demo_choice("pg-mod-system-env-device", "Device", &DEVICES, move || device.get(), move |d| device.set(d)))
        .demo(Invitation::new(theme, locale_now, media_url("dunes.jpg"), media_url("night.jpg")))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_follows_the_clock_of_the_device() {
        let twelve = locale("en-US", "UTC", false, TextDirection::Ltr);
        let day = locale("de-DE", "UTC", true, TextDirection::Ltr);
        assert_eq!(clock(20, 30, &day), "20:30");
        assert_eq!(clock(7, 5, &day), "07:05");
        for (hour, text) in [(0, "12:30 AM"), (9, "9:30 AM"), (12, "12:30 PM"), (20, "8:30 PM")] {
            assert_eq!(clock(hour, 30, &twelve), text);
        }
    }
}
