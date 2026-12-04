//! OS Video Effects card: Center Stage, Portrait (Background Blur + aperture), Studio Light
//! (+ intensity), Background Replacement (+ built-in presets), Reactions, Hand Gestures,
//! live reaction triggers, and native System Video Effects UI launcher.

use dioxus_signals::{ReadableExt, WritableExt};
use nativeview_camera::{CameraReactionKind, CameraVideoEffectKind};
use nativeview_dioxus::prelude::*;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
    Separator,
};

use crate::state::{invoke_camera, CameraDemoSignals};

fn refresh_video_effects(host: &DirectHostHandle, mut signals: CameraDemoSignals) -> bool {
    let sid = *signals.session_id.peek();
    invoke_camera(host, |client| {
        if let Ok(fx) = client.get_video_effects(sid) {
            let _ = signals.video_effects.try_write().map(|mut w| *w = fx);
        }
    })
    .is_some()
}

const APERTURE_PRESETS: [f32; 4] = [2.0, 2.8, 3.0, 4.0];
const STUDIO_PRESETS: [f32; 4] = [0.25, 0.5, 0.75, 1.0];

#[cfg(target_os = "macos")]
const BG_PRESETS: &[(&str, &str)] = &[
    ("Default (Blue)", ""),
    (
        "Dark Studio",
        "file:///System/Library/PrivateFrameworks/Portrait.framework/Versions/A/Resources/backgrounds/gradient/9_dark.png",
    ),
    (
        "Purple",
        "file:///System/Library/PrivateFrameworks/Portrait.framework/Versions/A/Resources/backgrounds/gradient/2_purple.png",
    ),
    (
        "Green",
        "file:///System/Library/PrivateFrameworks/Portrait.framework/Versions/A/Resources/backgrounds/gradient/7_green.png",
    ),
    (
        "Off-White",
        "file:///System/Library/PrivateFrameworks/Portrait.framework/Versions/A/Resources/backgrounds/gradient/8_off_white.png",
    ),
];
#[cfg(not(target_os = "macos"))]
const BG_PRESETS: &[(&str, &str)] = &[("Default", "")];

const REACTION_BUTTONS: [(&str, CameraReactionKind, &str); 8] = [
    ("cam-btn-react-heart", CameraReactionKind::Heart, "Heart"),
    ("cam-btn-react-thumbs-up", CameraReactionKind::ThumbsUp, "Thumbs Up"),
    ("cam-btn-react-thumbs-down", CameraReactionKind::ThumbsDown, "Thumbs Down"),
    ("cam-btn-react-balloons", CameraReactionKind::Balloons, "Balloons"),
    ("cam-btn-react-rain", CameraReactionKind::Rain, "Rain"),
    ("cam-btn-react-confetti", CameraReactionKind::Confetti, "Confetti"),
    ("cam-btn-react-lasers", CameraReactionKind::Lasers, "Lasers"),
    ("cam-btn-react-fireworks", CameraReactionKind::Fireworks, "Fireworks"),
];

fn next_preset_f32(cur: f32, presets: &[f32]) -> f32 {
    let idx = presets
        .iter()
        .position(|&p| (p - cur).abs() < 0.08)
        .map_or(0, |i| (i + 1) % presets.len());
    presets[idx]
}

fn bg_preset_index(url: &str) -> usize {
    if url.is_empty() || url.ends_with("/1_blue.png") {
        return 0;
    }
    BG_PRESETS
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(idx, (_, preset_url))| (*preset_url == url).then_some(idx))
        .unwrap_or(0)
}

#[component]
pub fn VideoEffectsCard(signals: CameraDemoSignals) -> Element {
    let theme = use_theme();
    let host = use_direct_host();
    let cur_sid = *signals.session_id.read();
    let effects = signals.video_effects.read().clone();

    let in_app_ok = effects.can_control_effects_in_app;
    let can_react = cur_sid != 0 && effects.can_perform_reactions;
    let bg_idx = bg_preset_index(&effects.background_replacement_url);
    let bg_name = BG_PRESETS[bg_idx].0;

    let toggle_effect = |effect: CameraVideoEffectKind, next_on: bool, label: &'static str| {
        let h = host.clone();
        let mut sig = signals;
        move |_| {
            let sid = *sig.session_id.read();
            match invoke_camera(&h, |c| c.set_video_effect_enabled(sid, effect, next_on)) {
                Some(Ok(())) => {
                    let _ = refresh_video_effects(&h, sig);
                    sig.set_status(format!(
                        "{label} → {}",
                        if next_on { "On" } else { "Off" }
                    ));
                }
                Some(Err(err)) => sig.set_status(format!("{label} failed: {err:?}")),
                None => sig.set_status("Direct camera host unavailable"),
            }
        }
    };

    let h_aperture = host.clone();
    let mut sig_aperture = signals;
    let cur_aperture = effects.portrait_aperture;

    let h_studio_int = host.clone();
    let mut sig_studio_int = signals;
    let cur_studio_int = effects.studio_light_intensity;

    let h_bg_url = host.clone();
    let mut sig_bg_url = signals;

    let h_sys_ui = host.clone();
    let mut sig_sys_ui = signals;

    let h_react = host.clone();
    let sig_react = signals;

    rsx! {
        Card {
            test_id: Some("cam-effects-card".to_owned()),
            variant: CardVariant::Outlined,
            padding: Some(14.0),
            gap: Some(12.0),

            view {
                nv_style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
                text {
                    nv_style: TypedStyle::new()
                        .font_size(theme.typography.heading.size)
                        .line_height_ratio(theme.typography.heading.line_height)
                        .font_weight(700)
                        .color(theme.text.primary),
                    "OS Video Effects & Reactions"
                }
                view {
                    nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                    if effects.center_stage_active {
                        Badge { label: "CS Active", variant: BadgeVariant::Accent }
                    }
                    if effects.portrait_active {
                        Badge { label: "Portrait Active", variant: BadgeVariant::Accent }
                    }
                    if effects.studio_light_active {
                        Badge { label: "Studio Active", variant: BadgeVariant::Accent }
                    }
                    if effects.background_replacement_active {
                        Badge { label: "BG Active", variant: BadgeVariant::Accent }
                    }
                    Button {
                        test_id: Some("cam-btn-system-effects-ui".to_owned()),
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        disabled: !effects.supports_system_effects_ui,
                        on_press: move |_| {
                            match invoke_camera(&h_sys_ui, |c| c.show_system_video_effects_ui()) {
                                Some(Ok(())) => sig_sys_ui.set_status("Opened OS Video Effects UI"),
                                Some(Err(err)) => sig_sys_ui.set_status(format!("System Effects UI failed: {err:?}")),
                                None => sig_sys_ui.set_status("Direct camera host unavailable"),
                            }
                        },
                        text { "System Effects UI" }
                    }
                }
            }

            // Effect toggles (Center Stage works publicly; Portrait/Studio/BG/Reactions via macOS Control Center protocol)
            view {
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("cam-btn-effect-center-stage".to_owned()),
                    variant: if effects.center_stage_enabled { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    on_press: toggle_effect(
                        CameraVideoEffectKind::CenterStage,
                        !effects.center_stage_enabled,
                        "Center Stage",
                    ),
                    text { if effects.center_stage_enabled { "Center Stage: On" } else { "Center Stage: Off" } }
                }
                Button {
                    test_id: Some("cam-btn-effect-portrait".to_owned()),
                    variant: if effects.portrait_enabled { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    disabled: !in_app_ok,
                    on_press: toggle_effect(
                        CameraVideoEffectKind::Portrait,
                        !effects.portrait_enabled,
                        "Portrait",
                    ),
                    text { if effects.portrait_enabled { "Portrait: On" } else { "Portrait: Off" } }
                }
                Button {
                    test_id: Some("cam-btn-effect-studio-light".to_owned()),
                    variant: if effects.studio_light_enabled { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    disabled: !in_app_ok,
                    on_press: toggle_effect(
                        CameraVideoEffectKind::StudioLight,
                        !effects.studio_light_enabled,
                        "Studio Light",
                    ),
                    text { if effects.studio_light_enabled { "Studio Light: On" } else { "Studio Light: Off" } }
                }
                Button {
                    test_id: Some("cam-btn-effect-bg-replace".to_owned()),
                    variant: if effects.background_replacement_enabled { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    disabled: !in_app_ok,
                    on_press: toggle_effect(
                        CameraVideoEffectKind::BackgroundReplacement,
                        !effects.background_replacement_enabled,
                        "Background",
                    ),
                    text { if effects.background_replacement_enabled { "Background: On" } else { "Background: Off" } }
                }
                Button {
                    test_id: Some("cam-btn-effect-reactions".to_owned()),
                    variant: if effects.reactions_enabled { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    disabled: !in_app_ok,
                    on_press: toggle_effect(
                        CameraVideoEffectKind::Reactions,
                        !effects.reactions_enabled,
                        "Reactions",
                    ),
                    text { if effects.reactions_enabled { "Reactions: On" } else { "Reactions: Off" } }
                }
                Button {
                    test_id: Some("cam-btn-effect-gestures".to_owned()),
                    variant: if effects.reaction_gestures_enabled { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    disabled: !in_app_ok,
                    on_press: toggle_effect(
                        CameraVideoEffectKind::ReactionGestures,
                        !effects.reaction_gestures_enabled,
                        "Hand Gestures",
                    ),
                    text { if effects.reaction_gestures_enabled { "Gestures: On" } else { "Gestures: Off" } }
                }
            }

            // Intensity & Background Preset controls
            view {
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("cam-btn-portrait-aperture".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: !in_app_ok,
                    on_press: move |_| {
                        let next = next_preset_f32(cur_aperture, &APERTURE_PRESETS);
                        let sid = *sig_aperture.session_id.read();
                        match invoke_camera(&h_aperture, |c| {
                            c.set_video_effect_intensity(sid, CameraVideoEffectKind::Portrait, next)
                        }) {
                            Some(Ok(())) => {
                                let _ = refresh_video_effects(&h_aperture, sig_aperture);
                                sig_aperture.set_status(format!("Portrait Blur → f/{next:.1}"));
                            }
                            Some(Err(err)) => sig_aperture.set_status(format!("Portrait aperture failed: {err:?}")),
                            None => sig_aperture.set_status("Direct camera host unavailable"),
                        }
                    },
                    text { "Portrait Blur: f/{effects.portrait_aperture:.1}" }
                }
                Button {
                    test_id: Some("cam-btn-studio-intensity".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: !in_app_ok,
                    on_press: move |_| {
                        let next = next_preset_f32(cur_studio_int, &STUDIO_PRESETS);
                        let sid = *sig_studio_int.session_id.read();
                        match invoke_camera(&h_studio_int, |c| {
                            c.set_video_effect_intensity(sid, CameraVideoEffectKind::StudioLight, next)
                        }) {
                            Some(Ok(())) => {
                                let _ = refresh_video_effects(&h_studio_int, sig_studio_int);
                                sig_studio_int.set_status(format!("Studio Light → {:.0}%", next * 100.0));
                            }
                            Some(Err(err)) => sig_studio_int.set_status(format!("Studio intensity failed: {err:?}")),
                            None => sig_studio_int.set_status("Direct camera host unavailable"),
                        }
                    },
                    text { "Studio Intensity: {effects.studio_light_intensity * 100.0:.0}%" }
                }
                Button {
                    test_id: Some("cam-btn-bg-preset".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: !in_app_ok,
                    on_press: move |_| {
                        let next_idx = (bg_idx + 1) % BG_PRESETS.len();
                        let (label, url) = BG_PRESETS[next_idx];
                        let sid = *sig_bg_url.session_id.read();
                        match invoke_camera(&h_bg_url, |c| c.set_background_replacement_url(sid, url)) {
                            Some(Ok(())) => {
                                let _ = refresh_video_effects(&h_bg_url, sig_bg_url);
                                sig_bg_url.set_status(format!("Background preset → {label}"));
                            }
                            Some(Err(err)) => sig_bg_url.set_status(format!("Background preset failed: {err:?}")),
                            None => sig_bg_url.set_status("Direct camera host unavailable"),
                        }
                    },
                    text { "BG Preset: {bg_name}" }
                }
            }

            Separator {}

            // Manual Reaction triggers
            view {
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                for (id, kind, label) in REACTION_BUTTONS {
                    {
                        let h = h_react.clone();
                        let mut sig = sig_react;
                        rsx! {
                            Button {
                                key: "{id}",
                                test_id: Some(id.to_owned()),
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                disabled: !(can_react && effects.available_reactions.contains(&kind)),
                                on_press: move |_| {
                                    let sid = *sig.session_id.read();
                                    match invoke_camera(&h, |c| c.perform_reaction(sid, kind)) {
                                        Some(Ok(())) => sig.set_status(format!("Triggered reaction: {label}")),
                                        Some(Err(err)) => sig.set_status(format!("Reaction {label} failed: {err:?}")),
                                        None => sig.set_status("Direct camera host unavailable"),
                                    }
                                },
                                text { "{label}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
