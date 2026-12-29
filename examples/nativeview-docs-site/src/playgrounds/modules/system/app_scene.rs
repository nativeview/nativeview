//! `module-app-scene`: drive `MemoryAppScene` multi-surface presence (`Adaptive`), singleton
//! secondary windows, anchored status flyouts, and `AppProgress` states.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app_scene::{
    AppPresence, AppProgress, AppSceneBackend, MemoryAppScene, ScreenRect, Size2f,
    SurfaceOpenSpec,
};
use nativeview_reactive::{LocalSignal, Memo, create_effect};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, AriaTriState, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProgressPreset {
    Clear,
    Normal,
    Indeterminate,
    Error,
}

impl ProgressPreset {
    const fn to_progress(self) -> AppProgress {
        match self {
            Self::Clear => AppProgress::Clear,
            Self::Normal => AppProgress::Normal(72),
            Self::Indeterminate => AppProgress::Indeterminate,
            Self::Error => AppProgress::Error(45),
        }
    }
}

fn progress_label(p: AppProgress) -> String {
    match p {
        AppProgress::Clear => "Idle".to_owned(),
        AppProgress::Normal(pct) => format!("{pct}% running"),
        AppProgress::Indeterminate => "Indeterminate".to_owned(),
        AppProgress::Error(pct) => format!("{pct}% error"),
        AppProgress::Warning(pct) => format!("{pct}% warning"),
    }
}

#[component]
pub fn AdaptiveSceneConsole(progress: LocalSignal<ProgressPreset>) -> impl View {
    let scene = Arc::new({
        let s = MemoryAppScene::new();
        let _ = s.set_app_presence(AppPresence::Adaptive);
        s
    });
    let settings_id = LocalSignal::new(None::<u32>);
    let flyout_id = LocalSignal::new(None::<u32>);
    let revision = LocalSignal::new(0_u32);

    let toggle_settings = {
        let scene = Arc::clone(&scene);
        move |()| {
            if let Some(id) = settings_id.peek() {
                let _ = scene.close_surface(id, true);
                settings_id.set(None);
                if scene.progress() == AppProgress::Clear
                    && progress.peek() != ProgressPreset::Clear
                {
                    progress.set(ProgressPreset::Clear);
                }
            } else if let Ok(id) = scene.open_surface(SurfaceOpenSpec::secondary_singleton(
                "settings",
                "Settings",
                680.0,
                480.0,
            )) {
                settings_id.set(Some(id));
            }
            revision.set(revision.peek().wrapping_add(1));
        }
    };

    let toggle_flyout = {
        let scene = Arc::clone(&scene);
        move |()| {
            let spec = SurfaceOpenSpec::status_flyout(
                "popover",
                1,
                Some(ScreenRect::new(1380.0, 0.0, 28.0, 25.0)),
                Size2f::new(340.0, 480.0),
            );
            if let Ok(opened) = scene.toggle_surface(spec) {
                flyout_id.set(opened);
                if opened.is_none()
                    && scene.progress() == AppProgress::Clear
                    && progress.peek() != ProgressPreset::Clear
                {
                    progress.set(ProgressPreset::Clear);
                }
            }
            revision.set(revision.peek().wrapping_add(1));
        }
    };

    let scene_progress = Arc::clone(&scene);
    create_effect(move || {
        let _ = scene_progress.set_app_progress(progress.get().to_progress());
        revision.set(revision.peek().wrapping_add(1));
    });

    let scene_presence = Arc::clone(&scene);
    let scene_progress_read = Arc::clone(&scene);
    let active_progress = Memo::new(move || {
        let _ = revision.get();
        scene_progress_read.progress()
    });

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "app-scene-card",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .gap(6.0)
                        .padding(14.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                },
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0)) {
                    Text(
                        move || {
                            let _ = revision.get();
                            match scene_presence.effective_presence() {
                                AppPresence::Standard => "Presence: Standard (Dock visible)",
                                AppPresence::Accessory => "Presence: Accessory (Menu bar)",
                                AppPresence::Adaptive => "Presence: Adaptive",
                            }
                        },
                        test_id: "app-scene-presence",
                        aria: AriaProps::new().live(AriaLive::Polite),
                        style: move || TypedStyle::new().font_size(13.5).font_weight(600).color(use_theme().text.primary),
                    )
                }
                Text(
                    move || {
                        let p = active_progress.get();
                        let s_open = if settings_id.get().is_some() { "open" } else { "closed" };
                        let f_open = if flyout_id.get().is_some() { "open" } else { "closed" };
                        format!("Settings: {s_open} · Flyout: {f_open} · {}", progress_label(p))
                    },
                    test_id: "app-scene-summary",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || TypedStyle::new().font_size(12.0).tabular_nums().color(use_theme().text.secondary),
                )
                if active_progress.get() != AppProgress::Clear {
                    Node(
                        test_id: "app-scene-progress-track",
                        aria: AriaProps::new()
                            .role(AriaRole::ProgressBar)
                            .label("App task progress")
                            .value_min(0.0_f32)
                            .value_max(100.0_f32)
                            .value_now(move || match active_progress.get() {
                                AppProgress::Normal(p)
                                | AppProgress::Error(p)
                                | AppProgress::Warning(p) => Some(f32::from(p)),
                                _ => None,
                            })
                            .value_text(move || Some(progress_label(active_progress.get()))),
                        style: move || {
                            let indeterminate = active_progress.get() == AppProgress::Indeterminate;
                            TypedStyle::row()
                                .width_pct(100.0)
                                .height_px(5.0)
                                .radius(3.0)
                                .overflow_clip()
                                .justify_content(if indeterminate {
                                    FlexJustify::Center
                                } else {
                                    FlexJustify::FlexStart
                                })
                                .background(use_theme().border.default)
                        },
                    ) {
                        Node(
                            aria: AriaProps::new().hidden(true),
                            style: move || {
                                let t = use_theme();
                                let (pct, fill) = match active_progress.get() {
                                    AppProgress::Normal(p) => (f32::from(p), t.status.accent.solid),
                                    AppProgress::Indeterminate => (38.0, t.status.accent.solid),
                                    AppProgress::Error(p) => (f32::from(p), t.status.danger.solid),
                                    AppProgress::Warning(p) => (f32::from(p), t.status.warning.solid),
                                    AppProgress::Clear => (0.0, t.status.accent.solid),
                                };
                                TypedStyle::new()
                                    .width_pct(pct)
                                    .height_pct(100.0)
                                    .radius(3.0)
                                    .background(fill)
                            },
                        )
                    }
                }
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: "Settings window",
                    test_id: "app-scene-settings",
                    aria_pressed: move || Some(AriaTriState::from(settings_id.get().is_some())),
                    size: ButtonSize::Sm,
                    variant: move || if settings_id.get().is_some() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: toggle_settings,
                )
                Button(
                    label: "Status flyout",
                    test_id: "app-scene-flyout",
                    aria_pressed: move || Some(AriaTriState::from(flyout_id.get().is_some())),
                    size: ButtonSize::Sm,
                    variant: move || if flyout_id.get().is_some() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: toggle_flyout,
                )
            }
        }
    }
}
// endregion: demo

const PROGRESS_CHOICES: [(ProgressPreset, &str, &str); 4] = [
    (ProgressPreset::Clear, "clear", "Clear"),
    (ProgressPreset::Normal, "normal", "72%"),
    (ProgressPreset::Indeterminate, "indeterminate", "Busy"),
    (ProgressPreset::Error, "error", "Error"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("app_scene.rs"), "demo")
}

#[component]
pub fn ModuleAppSceneDemo() -> impl View {
    let progress = LocalSignal::new(ProgressPreset::Clear);
    DemoPanel::new("pg-mod-app-scene-root")
        .control(demo_choice(
            "pg-mod-app-scene-progress",
            "Progress",
            &PROGRESS_CHOICES,
            move || progress.get(),
            move |p| progress.set(p),
        ))
        .demo(AdaptiveSceneConsole::new(progress))
        .build()
}
