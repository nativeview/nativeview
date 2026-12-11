//! The control bar under the viewfinder: last photo with its real dimensions, the shutter, and
//! the camera switch, torch and stop actions (each shown only when the live device supports it).
//! Its height never changes between phases, so the stage does not jump.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::tokens::{icon, text};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_svg::SvgPicture;
use nativeview_tables::tables::WhiteSpace;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, IconButton, Image, ImageFit, ImageSrc, use_theme};
use nativeview_view::{AnyView, Match, Node, Show, Text};

use super::art;
use super::model::{CaptureMode, Phase, Photo, Stage};
use super::rig::Camera;
use super::viewfinder::centered;

const THUMB: f32 = 40.0;
const SHUTTER: f32 = 52.0;

fn thumbnail(stage: LocalSignal<Stage>) -> Node {
    let url = move || stage.with(|s| s.photo.as_ref().map(Photo::src));
    Node::new()
        .test_id("camera-stage-thumb")
        .style(|| {
            let theme = use_theme();
            centered(TypedStyle::new())
                .width_px(THUMB)
                .height_px(THUMB)
                .flex_shrink(0.0)
                .radius(9.0)
                .overflow_clip()
                .bg(theme.surface.sunken)
                .border(1.0, theme.border.default)
        })
        .child(Match::new(url, |url: &Option<String>| match url {
            Some(url) => AnyView::new(
                Image::new(ImageSrc::Url(url.clone()))
                    .alt("Last captured photo")
                    .fit(ImageFit::Cover)
                    .test_id("camera-stage-photo")
                    .nv_style(TypedStyle::new().width_pct(100.0).height_pct(100.0)),
            ),
            None => AnyView::new(icon(art::CAMERA, 16.0, |t| t.text.tertiary)),
        }))
}

fn caption(stage: LocalSignal<Stage>) -> Node {
    let headline = move || {
        stage.with(|s| match &s.photo {
            Some(p) => p.dimensions(),
            None if s.is_live() => "Ready".to_owned(),
            None => "No photo".to_owned(),
        })
    };
    let detail = move || {
        stage.with(|s| match (&s.note, s.shooting, &s.photo) {
            (Some(note), _, _) => note.clone(),
            (None, true, _) => "Capturing…".to_owned(),
            (None, false, Some(p)) => p.format.to_owned(),
            (None, false, None) if s.is_live() => "Tap the shutter".to_owned(),
            _ => "Camera off".to_owned(),
        })
    };
    Node::new()
        // Flex items shrink to 0 here (no automatic minimum size): clip rather than draw over
        // the shutter on stages narrower than the caption.
        .style(TypedStyle::new().flex_col().gap(2.0).flex_shrink(1.0).overflow_clip())
        .child(Text(headline).test_id("camera-stage-photo-meta").style(|| {
            let theme = use_theme();
            text(13.0, 600, theme.text.primary).white_space(WhiteSpace::NoWrap)
        }))
        // Wraps between words: a long notice grows the bar instead of pushing the shutter out.
        .child(Text(detail).test_id("camera-stage-note").style(move || {
            let theme = use_theme();
            let color = if stage.with(|s| s.note.is_some()) { theme.status.danger.text } else { theme.text.secondary };
            text(12.0, 450, color)
        }))
}

fn shutter(stage: LocalSignal<Stage>, camera: Camera) -> AnyView {
    let ready = move || {
        stage.with(|s| s.is_live() && !s.shooting && !s.switching && !s.stopping_recording)
    };
    AnyView::new(
        IconButton::new("Take photo or record video")
            .test_id("camera-stage-shutter")
            .variant(ButtonVariant::Ghost)
            .disabled(move || !ready())
            .on_press(move |_| {
                if stage.with(|s| s.capture_mode == CaptureMode::Video) {
                    camera.toggle_recording();
                } else {
                    camera.shoot();
                }
            })
            .nv_style(move || {
                let theme = use_theme();
                Some(
                    TypedStyle::new()
                        .width_px(SHUTTER)
                        .height_px(SHUTTER)
                        .radius(999.0)
                        .padding(4.0)
                        .bg(theme.surface.base)
                        .border(3.0, theme.text.primary)
                        .opacity(if stage.with(Stage::is_live) { 1.0 } else { 0.35 }),
                )
            })
            .children(Node::new().style(move || {
                let theme = use_theme();
                let (video, recording, shooting) =
                    stage.with(|s| (s.capture_mode == CaptureMode::Video, s.recording, s.shooting));
                // The ring is SHUTTER − 2 × (3 px border + 4 px padding) = 38 px inside.
                let size = if recording { 20.0 } else if shooting { 30.0 } else { 38.0 };
                let radius = if recording { 5.0 } else { 999.0 };
                let fill = if video { theme.status.danger.solid } else { theme.text.primary };
                TypedStyle::new()
                    .width_px(size)
                    .height_px(size)
                    .radius(radius)
                    .bg(fill)
                    .transition_all()
            })),
    )
}

fn glyph(picture: SvgPicture) -> AnyView {
    AnyView::new(icon(picture, 18.0, |t| t.text.primary))
}

fn action(
    id: &'static str,
    label: &'static str,
    content: AnyView,
    disabled: impl Fn() -> bool + 'static,
    press: impl Fn() + 'static,
) -> AnyView {
    AnyView::new(
        IconButton::new(label)
            .test_id(id)
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Md)
            .disabled(disabled)
            .on_press(move |_| press())
            .children(content),
    )
}

fn actions(stage: LocalSignal<Stage>, camera: Camera) -> Node {
    let (switch, torch, stop) = (camera.clone(), camera.clone(), camera);
    Node::new()
        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).justify_content(FlexJustify::FlexEnd).gap(2.0))
        .child(Show::new(
            move || stage.with(|s| s.is_live() && s.next_device().is_some()),
            move || {
                let c = switch.clone();
                let busy = move || stage.with(|s| s.switching || s.shooting);
                action("camera-stage-switch", "Switch camera", glyph(art::SWITCH), busy, move || c.switch_device())
            },
        ))
        .child(Show::new(
            move || stage.with(|s| s.is_live() && s.torch_supported),
            move || {
                let c = torch.clone();
                let state = Match::new(move || stage.with(|s| s.torch_on), |on: &bool| {
                    glyph(if *on { art::TORCH_ON } else { art::TORCH_OFF })
                });
                let busy = move || stage.with(|s| s.switching);
                action("camera-stage-torch", "Toggle torch", AnyView::new(state), busy, move || c.toggle_torch())
            },
        ))
        .child(Show::new(
            move || stage.with(|s| s.is_live() || s.phase == Phase::Requesting),
            move || {
                let c = stop.clone();
                Button::new()
                    .test_id("camera-stage-stop")
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .on_press(move |_| c.stop())
                    .nv_style(TypedStyle::new().radius(999.0).padding_xy(12.0, 0.0))
                    .children(Text("Stop"))
            },
        ))
}

/// Thumbnail · shutter · actions with the shutter centred: both sides share the rest equally,
/// which leaves the caption ~78 px on a 390 px phone, enough for "1920×1080".
pub(super) fn control_bar(stage: LocalSignal<Stage>, camera: Camera) -> Node {
    let side = || TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0).flex_grow(1.0).flex_basis_px(0.0);
    Node::new()
        .test_id("camera-stage-controls")
        .style(TypedStyle::new().width_pct(100.0).min_height_px(SHUTTER).flex_row().align_items(FlexAlign::Center).gap(8.0))
        .child(Node::new().style(side()).child(thumbnail(stage)).child(caption(stage)))
        .child(shutter(stage, camera.clone()))
        .child(Node::new().style(side().justify_content(FlexJustify::FlexEnd)).child(actions(stage, camera)))
}
