//! OS Video Effects card: Center Stage, Portrait (Background Blur + aperture), Studio Light
//! (+ intensity), Background Replacement (+ built-in presets), Reactions, Hand Gestures,
//! live reaction triggers, and native System Video Effects UI launcher.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{DirectHostHandle, use_direct_host};
use nativeview_camera::{CameraReactionKind, CameraVideoEffectKind, CameraVideoEffectsState};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator, use_theme,
};
use nativeview_view::{AnyView, Show, View, component, view};

use crate::state::{CameraDemoSignals, invoke_camera};

fn refresh_video_effects(host: &DirectHostHandle, signals: &CameraDemoSignals) -> bool {
    let sid = signals.session_id.peek();
    invoke_camera(host, |client| {
        if let Ok(fx) = client.get_video_effects(sid) {
            signals.video_effects.set(fx);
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
    (
        "cam-btn-react-thumbs-up",
        CameraReactionKind::ThumbsUp,
        "Thumbs Up",
    ),
    (
        "cam-btn-react-thumbs-down",
        CameraReactionKind::ThumbsDown,
        "Thumbs Down",
    ),
    (
        "cam-btn-react-balloons",
        CameraReactionKind::Balloons,
        "Balloons",
    ),
    ("cam-btn-react-rain", CameraReactionKind::Rain, "Rain"),
    (
        "cam-btn-react-confetti",
        CameraReactionKind::Confetti,
        "Confetti",
    ),
    ("cam-btn-react-lasers", CameraReactionKind::Lasers, "Lasers"),
    (
        "cam-btn-react-fireworks",
        CameraReactionKind::Fireworks,
        "Fireworks",
    ),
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

/// One OS video-effect toggle button: static spec, rendered by [`effect_toggle_button`].
#[derive(Clone, Copy)]
struct EffectToggle {
    test_id: &'static str,
    effect: CameraVideoEffectKind,
    label: &'static str,
    status_label: &'static str,
    active_variant: ButtonVariant,
    requires_in_app: bool,
    read_enabled: fn(&CameraVideoEffectsState) -> bool,
}

const EFFECT_TOGGLES: [EffectToggle; 6] = [
    EffectToggle {
        test_id: "cam-btn-effect-center-stage",
        effect: CameraVideoEffectKind::CenterStage,
        label: "Center Stage",
        status_label: "Center Stage",
        active_variant: ButtonVariant::Primary,
        requires_in_app: false,
        read_enabled: |fx| fx.center_stage_enabled,
    },
    EffectToggle {
        test_id: "cam-btn-effect-portrait",
        effect: CameraVideoEffectKind::Portrait,
        label: "Portrait",
        status_label: "Portrait",
        active_variant: ButtonVariant::Primary,
        requires_in_app: true,
        read_enabled: |fx| fx.portrait_enabled,
    },
    EffectToggle {
        test_id: "cam-btn-effect-studio-light",
        effect: CameraVideoEffectKind::StudioLight,
        label: "Studio Light",
        status_label: "Studio Light",
        active_variant: ButtonVariant::Primary,
        requires_in_app: true,
        read_enabled: |fx| fx.studio_light_enabled,
    },
    EffectToggle {
        test_id: "cam-btn-effect-bg-replace",
        effect: CameraVideoEffectKind::BackgroundReplacement,
        label: "Background",
        status_label: "Background",
        active_variant: ButtonVariant::Primary,
        requires_in_app: true,
        read_enabled: |fx| fx.background_replacement_enabled,
    },
    EffectToggle {
        test_id: "cam-btn-effect-reactions",
        effect: CameraVideoEffectKind::Reactions,
        label: "Reactions",
        status_label: "Reactions",
        active_variant: ButtonVariant::Secondary,
        requires_in_app: true,
        read_enabled: |fx| fx.reactions_enabled,
    },
    EffectToggle {
        test_id: "cam-btn-effect-gestures",
        effect: CameraVideoEffectKind::ReactionGestures,
        label: "Gestures",
        status_label: "Hand Gestures",
        active_variant: ButtonVariant::Secondary,
        requires_in_app: true,
        read_enabled: |fx| fx.reaction_gestures_enabled,
    },
];

fn effect_toggle_button(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    spec: EffectToggle,
) -> AnyView {
    let EffectToggle {
        test_id,
        effect,
        label,
        status_label,
        active_variant,
        requires_in_app,
        read_enabled,
    } = spec;
    let h = host.clone();
    let s_var = signals.clone();
    let s_dis = signals.clone();
    let s_cb = signals.clone();
    let s_lbl = signals.clone();
    AnyView::new(view! {
        Button(
            test_id: test_id,
            variant: move || {
                if s_var.video_effects.with(read_enabled) {
                    active_variant
                } else {
                    ButtonVariant::Outline
                }
            },
            size: ButtonSize::Sm,
            disabled: move || {
                requires_in_app
                    && !s_dis
                        .video_effects
                        .with(|fx| fx.can_control_effects_in_app)
            },
            on_press: move |()| {
                let next_on = !read_enabled(&s_cb.video_effects.peek());
                let sid = s_cb.session_id.peek();
                match invoke_camera(&h, |c| c.set_video_effect_enabled(sid, effect, next_on)) {
                    Some(Ok(())) => {
                        let _ = refresh_video_effects(&h, &s_cb);
                        s_cb.set_status(format!(
                            "{status_label} → {}",
                            if next_on { "On" } else { "Off" }
                        ));
                    }
                    Some(Err(err)) => s_cb.set_status(format!("{status_label} failed: {err:?}")),
                    None => s_cb.set_status("Direct camera host unavailable"),
                }
            },
        ) {
            Text(move || {
                if s_lbl.video_effects.with(read_enabled) {
                    format!("{label}: On")
                } else {
                    format!("{label}: Off")
                }
            })
        }
    })
}

#[component]
pub fn VideoEffectsCard(signals: CameraDemoSignals) -> impl View {
    let host = use_direct_host();

    let effect_buttons: Vec<AnyView> = EFFECT_TOGGLES
        .into_iter()
        .map(|spec| effect_toggle_button(&host, &signals, spec))
        .collect();

    let reaction_buttons: Vec<AnyView> = REACTION_BUTTONS
        .into_iter()
        .map(|(id, kind, label)| {
            let h = host.clone();
            let s_dis = signals.clone();
            let s_cb = signals.clone();
            AnyView::new(view! {
                Button(
                    test_id: id,
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: move || {
                        let cur_sid = s_dis.session_id.get();
                        let allowed = s_dis.video_effects.with(|fx| {
                            cur_sid != 0
                                && fx.can_perform_reactions
                                && fx.available_reactions.contains(&kind)
                        });
                        !allowed
                    },
                    on_press: move |()| {
                        let sid = s_cb.session_id.peek();
                        match invoke_camera(&h, |c| c.perform_reaction(sid, kind)) {
                            Some(Ok(())) => s_cb.set_status(format!("Triggered reaction: {label}")),
                            Some(Err(err)) => {
                                s_cb.set_status(format!("Reaction {label} failed: {err:?}"));
                            }
                            None => s_cb.set_status("Direct camera host unavailable"),
                        }
                    },
                ) {
                    Text(label)
                }
            })
        })
        .collect();

    let s_cs = signals.clone();
    let s_port = signals.clone();
    let s_stud = signals.clone();
    let s_bg = signals.clone();
    let cs_badge = Show::new(
        move || s_cs.video_effects.with(|fx| fx.center_stage_active),
        move || view! { Badge(label: "CS Active", variant: BadgeVariant::Accent) },
    );
    let portrait_badge = Show::new(
        move || s_port.video_effects.with(|fx| fx.portrait_active),
        move || view! { Badge(label: "Portrait Active", variant: BadgeVariant::Accent) },
    );
    let studio_badge = Show::new(
        move || s_stud.video_effects.with(|fx| fx.studio_light_active),
        move || view! { Badge(label: "Studio Active", variant: BadgeVariant::Accent) },
    );
    let bg_badge = Show::new(
        move || {
            s_bg.video_effects
                .with(|fx| fx.background_replacement_active)
        },
        move || view! { Badge(label: "BG Active", variant: BadgeVariant::Accent) },
    );

    let h_sys_ui = host.clone();
    let h_aperture = host.clone();
    let h_studio_int = host.clone();
    let h_bg_url = host;

    let s_sys_dis = signals.clone();
    let s_sys_cb = signals.clone();
    let s_ap_dis = signals.clone();
    let s_ap_cb = signals.clone();
    let s_ap_lbl = signals.clone();
    let s_st_dis = signals.clone();
    let s_st_cb = signals.clone();
    let s_st_lbl = signals.clone();
    let s_bg_dis = signals.clone();
    let s_bg_cb = signals.clone();
    let s_bg_lbl = signals;

    view! {
        Card(
            test_id: "cam-effects-card",
            variant: CardVariant::Outlined,
            padding: 14.0,
            gap: 12.0,
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Text(
                    "OS Video Effects & Reactions",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.heading.size)
                            .line_height_ratio(theme.typography.heading.line_height)
                            .font_weight(700)
                            .color(theme.text.primary)
                    },
                )
                Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                    {cs_badge}
                    {portrait_badge}
                    {studio_badge}
                    {bg_badge}
                    Button(
                        test_id: "cam-btn-system-effects-ui",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        disabled: move || {
                            !s_sys_dis
                                .video_effects
                                .with(|fx| fx.supports_system_effects_ui)
                        },
                        on_press: move |()| {
                            match invoke_camera(&h_sys_ui, |c| c.show_system_video_effects_ui()) {
                                Some(Ok(())) => s_sys_cb.set_status("Opened OS Video Effects UI"),
                                Some(Err(err)) => {
                                    s_sys_cb
                                        .set_status(format!("System Effects UI failed: {err:?}"));
                                }
                                None => s_sys_cb.set_status("Direct camera host unavailable"),
                            }
                        },
                    ) {
                        Text("System Effects UI")
                    }
                }
            }

            // Effect toggles
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                {effect_buttons}
            }

            // Intensity & Background Preset controls
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    test_id: "cam-btn-portrait-aperture",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: move || {
                        !s_ap_dis
                            .video_effects
                            .with(|fx| fx.can_control_effects_in_app)
                    },
                    on_press: move |()| {
                        let cur_aperture = s_ap_cb.video_effects.peek().portrait_aperture;
                        let next = next_preset_f32(cur_aperture, &APERTURE_PRESETS);
                        let sid = s_ap_cb.session_id.peek();
                        match invoke_camera(&h_aperture, |c| {
                            c.set_video_effect_intensity(sid, CameraVideoEffectKind::Portrait, next)
                        }) {
                            Some(Ok(())) => {
                                let _ = refresh_video_effects(&h_aperture, &s_ap_cb);
                                s_ap_cb.set_status(format!("Portrait Blur → f/{next:.1}"));
                            }
                            Some(Err(err)) => {
                                s_ap_cb.set_status(format!("Portrait aperture failed: {err:?}"));
                            }
                            None => s_ap_cb.set_status("Direct camera host unavailable"),
                        }
                    },
                ) {
                    Text(move || {
                        let ap = s_ap_lbl.video_effects.with(|fx| fx.portrait_aperture);
                        format!("Portrait Blur: f/{ap:.1}")
                    })
                }
                Button(
                    test_id: "cam-btn-studio-intensity",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: move || {
                        !s_st_dis
                            .video_effects
                            .with(|fx| fx.can_control_effects_in_app)
                    },
                    on_press: move |()| {
                        let cur_studio_int = s_st_cb.video_effects.peek().studio_light_intensity;
                        let next = next_preset_f32(cur_studio_int, &STUDIO_PRESETS);
                        let sid = s_st_cb.session_id.peek();
                        match invoke_camera(&h_studio_int, |c| {
                            c.set_video_effect_intensity(
                                sid,
                                CameraVideoEffectKind::StudioLight,
                                next,
                            )
                        }) {
                            Some(Ok(())) => {
                                let _ = refresh_video_effects(&h_studio_int, &s_st_cb);
                                s_st_cb
                                    .set_status(format!("Studio Light → {:.0}%", next * 100.0));
                            }
                            Some(Err(err)) => {
                                s_st_cb.set_status(format!("Studio intensity failed: {err:?}"));
                            }
                            None => s_st_cb.set_status("Direct camera host unavailable"),
                        }
                    },
                ) {
                    Text(move || {
                        let intensity = s_st_lbl
                            .video_effects
                            .with(|fx| fx.studio_light_intensity);
                        format!("Studio Intensity: {:.0}%", intensity * 100.0)
                    })
                }
                Button(
                    test_id: "cam-btn-bg-preset",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: move || {
                        !s_bg_dis
                            .video_effects
                            .with(|fx| fx.can_control_effects_in_app)
                    },
                    on_press: move |()| {
                        let cur_url = s_bg_cb.video_effects.peek().background_replacement_url;
                        let bg_idx = bg_preset_index(&cur_url);
                        let next_idx = (bg_idx + 1) % BG_PRESETS.len();
                        let (label, url) = BG_PRESETS[next_idx];
                        let sid = s_bg_cb.session_id.peek();
                        match invoke_camera(&h_bg_url, |c| {
                            c.set_background_replacement_url(sid, url)
                        }) {
                            Some(Ok(())) => {
                                let _ = refresh_video_effects(&h_bg_url, &s_bg_cb);
                                s_bg_cb.set_status(format!("Background preset → {label}"));
                            }
                            Some(Err(err)) => {
                                s_bg_cb.set_status(format!("Background preset failed: {err:?}"));
                            }
                            None => s_bg_cb.set_status("Direct camera host unavailable"),
                        }
                    },
                ) {
                    Text(move || {
                        let bg_name = s_bg_lbl
                            .video_effects
                            .with(|fx| BG_PRESETS[bg_preset_index(&fx.background_replacement_url)].0);
                        format!("BG Preset: {bg_name}")
                    })
                }
            }

            Separator()

            // Manual Reaction triggers
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                {reaction_buttons}
            }
        }
    }
}
