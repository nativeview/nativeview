//! Section-adaptive controls for the persistent Camera stage: reacts to the active docs chapter
//! via [`nativeview_docs::state::StageContext`] while keeping the live viewfinder & `MediaStream`
//! running uninterrupted.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::primitives::stage::{StageActionSpec, StageActionStrip};
use nativeview_docs::tokens::{control, surface, text};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Image, ImageFit, ImageSrc, Separator, use_theme};
use nativeview_view::{AnyView, AriaProps, Match, Node, Show, Text};

use super::model::{CaptureMode, Stage};
use super::rig::Camera;

/// Adaptive camera-stage chapter derived from the active sibling guide route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CameraChapter {
    /// `/docs/modules/camera`: compact overview + primary quick bar.
    Overview,
    /// `/docs/modules/camera/capture-photo-and-video`: Photo/Video switch, Record CTA, latency, media strip.
    Capture,
    /// `/docs/modules/camera/zoom-focus-and-exposure` or `controls-and-effects` / `preview-and-coordinates`.
    Optics,
    /// `/docs/modules/camera/device-discovery`, `devices-and-formats`, or other sibling guides.
    Devices,
}

impl CameraChapter {
    pub(super) fn from_slug(slug: Option<&str>) -> Self {
        match slug {
            None => Self::Overview,
            Some("capture-photo-and-video") => Self::Capture,
            Some(
                "zoom-focus-and-exposure" | "controls-and-effects" | "preview-and-coordinates",
            ) => Self::Optics,
            Some(_) => Self::Devices,
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Capture => "Photo & Video Capture",
            Self::Optics => "Zoom, Focus & Exposure",
            Self::Devices => "Device Discovery",
        }
    }
}

fn pill_button(
    test_id: impl Into<String>,
    label: impl Fn() -> String + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    let tid = test_id.into();
    AnyView::new(
        Node::new()
            .test_id(tid)
            .aria(AriaProps::new().role(AriaRole::Button))
            .style(move || {
                let theme = use_theme();
                let on = active();
                let bg = if on {
                    theme.status.accent.subtle
                } else {
                    surface::elevated(&theme)
                };
                let mut s = control(&theme, bg)
                    .flex_shrink(0.0)
                    .padding_xy(9.0, 4.0)
                    .radius(999.0)
                    .cursor(CursorKind::Pointer);
                if on {
                    s = s.border(1.0, theme.status.accent.solid);
                }
                s
            })
            .on_press(move |_| on_press())
            .child(Text(label).style(move || {
                let theme = use_theme();
                let color = if active() {
                    theme.status.accent.text
                } else {
                    theme.text.primary
                };
                text(11.5, 600, color)
            })),
    )
}

fn capture_panel(stage: LocalSignal<Stage>, camera: Camera) -> AnyView {
    let c_photo = camera.clone();
    let c_video = camera.clone();
    let c_cta = camera;

    let mode_row = Node::new()
        .style(
            TypedStyle::row()
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0),
        )
        .child(
            Node::new()
                .style(TypedStyle::row().align_items(FlexAlign::Center).gap(6.0))
                .child(pill_button(
                    "camera-stage-mode-photo",
                    || "Photo".to_owned(),
                    move || stage.with(|s| s.capture_mode == CaptureMode::Photo),
                    move || c_photo.set_capture_mode(CaptureMode::Photo),
                ))
                .child(pill_button(
                    "camera-stage-mode-video",
                    || "Video".to_owned(),
                    move || stage.with(|s| s.capture_mode == CaptureMode::Video),
                    move || c_video.set_capture_mode(CaptureMode::Video),
                )),
        )
        .child(
            Button::new()
                .test_id("camera-stage-capture-cta")
                .variant(ButtonVariant::Primary)
                .size(ButtonSize::Sm)
                .disabled(move || stage.with(|s| !s.is_live() || s.switching || s.shooting))
                .on_press(move |_| {
                    if stage.with(|s| s.capture_mode == CaptureMode::Video) {
                        c_cta.toggle_recording();
                    } else {
                        c_cta.shoot();
                    }
                })
                .nv_style(TypedStyle::new().radius(999.0).padding_xy(12.0, 0.0))
                .children(Text(move || {
                    stage.with(|s| match (s.capture_mode, s.recording) {
                        (CaptureMode::Photo, _) => "Take Photo",
                        (CaptureMode::Video, false) => "Record",
                        (CaptureMode::Video, true) => "Stop Rec",
                    })
                })),
        );

    let telemetry = Node::new()
        .style(
            TypedStyle::row()
                .width_pct(100.0)
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0),
        )
        .child(
            Text(move || {
                stage.with(|s| match (s.recording, s.last_capture_ms) {
                    (true, _) => "Recording…".to_owned(),
                    (false, Some(ms)) => format!("Latency: {ms} ms"),
                    (false, None) if s.is_live() => "Latency: ready (ms)".to_owned(),
                    (false, None) => "Enable camera to measure capture ms".to_owned(),
                })
            })
            .test_id("camera-stage-latency")
            .style(|| {
                let theme = use_theme();
                text(11.0, 500, theme.text.secondary)
                    .font_family(theme.typography.code.family.css())
            }),
        )
        .child(Show::new(
            move || stage.with(|s| s.last_video.is_some()),
            move || {
                Text(move || {
                    stage.with(|s| {
                        s.last_video
                            .as_ref()
                            .map_or_else(String::new, |v| format!("Clip {}", v.summary()))
                    })
                })
                .test_id("camera-stage-video-meta")
                .style(|| {
                    let theme = use_theme();
                    text(11.0, 500, theme.status.accent.text)
                        .font_family(theme.typography.code.family.css())
                })
            },
        ));

    let strip = Match::new(
        move || {
            stage.with(|s| {
                s.recent_photos()
                    .into_iter()
                    .map(|p| (p.src(), p.dimensions()))
                    .collect::<Vec<_>>()
            })
        },
        |items: &Vec<(String, String)>| {
            if items.is_empty() {
                return AnyView::new(
                    Text("Captured photos appear here.")
                        .test_id("camera-stage-media-strip")
                        .style(|| text(11.0, 450, use_theme().text.tertiary)),
                );
            }
            let tiles: Vec<AnyView> = items
                .iter()
                .enumerate()
                .map(|(idx, (src, dims))| {
                    AnyView::new(
                        Node::new()
                            .test_id(format!("camera-stage-media-item-{idx}"))
                            .style(|| {
                                let theme = use_theme();
                                TypedStyle::row()
                                    .align_items(FlexAlign::Center)
                                    .gap(6.0)
                                    .padding_xy(6.0, 4.0)
                                    .radius(8.0)
                                    .bg(theme.surface.sunken)
                                    .border(1.0, theme.border.subtle)
                            })
                            .child(
                                Image::new(ImageSrc::Url(src.clone()))
                                    .alt("Captured still")
                                    .fit(ImageFit::Cover)
                                    .nv_style(
                                        TypedStyle::new()
                                            .width_px(24.0)
                                            .height_px(24.0)
                                            .radius(5.0)
                                            .overflow_clip(),
                                    ),
                            )
                            .child(Text(dims.clone()).style(|| {
                                let theme = use_theme();
                                text(10.5, 500, theme.text.secondary)
                                    .font_family(theme.typography.code.family.css())
                            })),
                    )
                })
                .collect();
            AnyView::new(
                Node::new()
                    .test_id("camera-stage-media-strip")
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    )
                    .children(tiles),
            )
        },
    );

    AnyView::new(
        Node::new()
            .test_id("camera-stage-capture-panel")
            .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(8.0))
            .child(mode_row)
            .child(telemetry)
            .child(strip)
            .child(StageActionStrip::new(
                Some("Apply".to_owned()),
                vec![
                    StageActionSpec::new("take-photo", "Take Photo", "camera.shoot", None)
                        .for_stage("camera"),
                    StageActionSpec::new("video-mode", "Video Mode", "camera.mode", Some("video"))
                        .for_stage("camera"),
                ],
            )),
    )
}

fn optics_panel(stage: LocalSignal<Stage>, camera: Camera) -> AnyView {
    let zoom_presets: Vec<AnyView> = [(1.0f32, "1x", "1×"), (2.0, "2x", "2×"), (3.0, "3x", "3×")]
        .into_iter()
        .map(|(z, slug, label)| {
            let c = camera.clone();
            pill_button(
                format!("camera-stage-preset-zoom-{slug}"),
                move || label.to_owned(),
                move || stage.with(|s| (s.zoom - z).abs() < 0.15),
                move || c.set_zoom(z),
            )
        })
        .collect();

    let ev_presets: Vec<AnyView> = [(-1.0f32, "minus", "-1 EV"), (0.0, "zero", "0 EV"), (1.0, "plus", "+1 EV")]
        .into_iter()
        .map(|(ev, slug, label)| {
            let c = camera.clone();
            pill_button(
                format!("camera-stage-ev-{slug}"),
                move || label.to_owned(),
                move || stage.with(|s| (s.exposure_ev - ev).abs() < 0.15),
                move || c.set_exposure_bias(ev),
            )
        })
        .collect();

    let c_focus = camera.clone();
    let c_torch = camera;
    AnyView::new(
        Node::new()
            .test_id("camera-stage-optics-panel")
            .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(8.0))
            .child(
                Node::new()
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    )
                    .child(Text("Zoom").style(|| text(11.0, 600, use_theme().text.secondary)))
                    .children(zoom_presets)
                    .child(pill_button(
                        "camera-stage-focus-center",
                        || "AF Center".to_owned(),
                        move || stage.with(|s| s.focus_point.is_some()),
                        move || c_focus.focus_at(0.5, 0.5),
                    ))
                    .child(pill_button(
                        "camera-stage-optics-torch",
                        move || {
                            if stage.with(|s| s.torch_on) {
                                "Torch On".to_owned()
                            } else {
                                "Torch".to_owned()
                            }
                        },
                        move || stage.with(|s| s.torch_on),
                        move || c_torch.toggle_torch(),
                    )),
            )
            .child(
                Node::new()
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    )
                    .child(Text("Exposure").style(|| text(11.0, 600, use_theme().text.secondary)))
                    .children(ev_presets),
            )
            .child(
                Text(move || {
                    stage.with(|s| {
                        let focus = s
                            .focus_point
                            .map_or("Auto", |_| "Locked (0.5, 0.5)");
                        format!(
                            "Zoom {:.1}× · EV {:+.1} · AF {focus}",
                            s.zoom, s.exposure_ev
                        )
                    })
                })
                .test_id("camera-stage-optics-readout")
                .style(|| {
                    let theme = use_theme();
                    text(11.0, 500, theme.text.secondary)
                        .font_family(theme.typography.code.family.css())
                }),
            )
            .child(StageActionStrip::new(
                Some("Apply".to_owned()),
                vec![
                    StageActionSpec::new("zoom-2x", "2× Zoom", "camera.zoom", Some("2.0"))
                        .for_stage("camera"),
                    StageActionSpec::new("af-center", "AF Center", "camera.focus", Some("center"))
                        .for_stage("camera"),
                    StageActionSpec::new("ev-plus", "+1 EV", "camera.exposure", Some("1.0"))
                        .for_stage("camera"),
                ],
            )),
    )
}

fn devices_panel(stage: LocalSignal<Stage>, camera: Camera) -> AnyView {
    let cam_list = camera.clone();
    let list = Match::new(
        move || {
            stage.with(|s| {
                s.devices
                    .iter()
                    .map(|d| {
                        (
                            d.name.clone(),
                            d.facing_label(),
                            d.lens_label(),
                            format!("{:.1}×–{:.1}×", d.min_zoom, d.max_zoom),
                            d.has_torch,
                        )
                    })
                    .collect::<Vec<_>>()
            })
        },
        move |devices: &Vec<(String, &'static str, &'static str, String, bool)>| {
            if devices.is_empty() {
                return AnyView::new(
                    Text("Enable camera to list connected sensors, lenses, and zoom ranges.")
                        .test_id("camera-stage-device-specs")
                        .style(|| text(11.5, 450, use_theme().text.secondary)),
                );
            }
            let rows: Vec<AnyView> = devices
                .iter()
                .enumerate()
                .map(|(idx, (name, facing, lens, zoom_range, torch))| {
                    let c = cam_list.clone();
                    let specs = if *torch {
                        format!("{facing} · {lens} · {zoom_range} · Torch")
                    } else {
                        format!("{facing} · {lens} · {zoom_range}")
                    };
                    let selected = move || stage.with(|s| s.device == idx);
                    AnyView::new(
                        Node::new()
                            .test_id(format!("camera-stage-device-{idx}"))
                            .aria(AriaProps::new().role(AriaRole::Button).label(name.clone()))
                            .on_press(move |_| c.select_device(idx))
                            .style(move || {
                                let theme = use_theme();
                                let on = selected();
                                TypedStyle::col()
                                    .width_pct(100.0)
                                    .gap(2.0)
                                    .padding_xy(10.0, 6.0)
                                    .radius(8.0)
                                    .cursor(CursorKind::Pointer)
                                    .bg(if on {
                                        theme.status.accent.subtle
                                    } else {
                                        theme.surface.sunken
                                    })
                                    .border(
                                        1.0,
                                        if on {
                                            theme.status.accent.solid
                                        } else {
                                            theme.border.subtle
                                        },
                                    )
                            })
                            .child(Text(name.clone()).style(move || {
                                let theme = use_theme();
                                text(12.0, 600, if selected() { theme.status.accent.text } else { theme.text.primary })
                            }))
                            .child(Text(specs).style(|| {
                                let theme = use_theme();
                                text(10.5, 500, theme.text.secondary)
                                    .font_family(theme.typography.code.family.css())
                            })),
                    )
                })
                .collect();
            AnyView::new(
                Node::new()
                    .test_id("camera-stage-device-specs")
                    .style(TypedStyle::col().width_pct(100.0).gap(6.0))
                    .children(rows),
            )
        },
    );

    AnyView::new(
        Node::new()
            .test_id("camera-stage-device-picker")
            .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(8.0))
            .child(list)
            .child(StageActionStrip::new(
                Some("Apply".to_owned()),
                vec![
                    StageActionSpec::new("switch-cam", "Switch Camera", "camera.switch", None)
                        .for_stage("camera"),
                    StageActionSpec::new("zoom-2x", "2× Zoom", "camera.zoom", Some("2.0"))
                        .for_stage("camera"),
                ],
            )),
    )
}

fn overview_panel() -> AnyView {
    AnyView::new(StageActionStrip::new(
        Some("Quick actions".to_owned()),
        vec![
            StageActionSpec::new("zoom-2x", "2× Zoom", "camera.zoom", Some("2.0"))
                .for_stage("camera"),
            StageActionSpec::new("take-photo", "Take Photo", "camera.shoot", None)
                .for_stage("camera"),
            StageActionSpec::new("video-mode", "Video Mode", "camera.mode", Some("video"))
                .for_stage("camera"),
        ],
    ))
}

/// Renders the chapter header badge + adaptive section controls beneath the viewfinder.
pub(super) fn chapter_panel(
    stage: LocalSignal<Stage>,
    camera: Camera,
    chapter: impl Fn() -> CameraChapter + Copy + 'static,
) -> AnyView {
    let cam = camera;
    AnyView::new(
        Node::new()
            .test_id("camera-stage-adaptive")
            .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(8.0))
            .child(Separator::new())
            .child(
                Node::new()
                    .style(
                        TypedStyle::row()
                            .width_pct(100.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(6.0),
                    )
                    .child(
                        Text(move || chapter().label())
                            .test_id("camera-stage-chapter-badge")
                            .style(|| {
                                let theme = use_theme();
                                text(10.5, 600, theme.text.secondary).letter_spacing(0.2)
                            }),
                    )
                    .child(Show::new(
                        move || stage.with(Stage::is_live),
                        || {
                            Text("Stream persistent")
                                .test_id("camera-stage-stream-persistent")
                                .style(|| {
                                    let theme = use_theme();
                                    text(10.0, 600, theme.status.success.text)
                                        .padding_xy(6.0, 1.0)
                                        .radius(999.0)
                                        .bg(theme.status.success.subtle)
                                })
                        },
                    )),
            )
            .child(Match::new(chapter, move |c: &CameraChapter| match c {
                CameraChapter::Overview => overview_panel(),
                CameraChapter::Capture => capture_panel(stage, cam.clone()),
                CameraChapter::Optics => optics_panel(stage, cam.clone()),
                CameraChapter::Devices => devices_panel(stage, cam.clone()),
            })),
    )
}
