//! The `4:3` viewfinder: a dark optical surface that shows the demo overlay until a session
//! streams into its `nv.camera.preview` layer, plus the per-phase call to action, status chip,
//! zoom stops and blocked-state explanation.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_camera::{CameraMirrorMode, CameraPreviewTable, CameraResizeMode};
use nativeview_docs::tokens::{icon, text};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_svg::{Svg, SvgPicture};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::TextAlign;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Polarity, Theme, use_theme};
use nativeview_view::{AnyView, Match, Node, Show, Text, table_effect};

use super::art;
use super::model::{Phase, Stage};
use super::rig::Camera;

/// The viewfinder is an optical surface, dark under either page theme: its colors come from the
/// dark variant of the page theme (same skin, accent, and contrast level). It reads the page theme,
/// so call it inside reactive closures (styles, keys) to follow theme switches live.
pub(super) fn optics() -> Theme {
    let page = use_theme();
    let polarity = if page.is_high_contrast() { Polarity::HighContrastDark } else { Polarity::Dark };
    Theme::preset(polarity, page.skin)
        .with_accent(page.accent)
        .with_radius(page.base_radius())
}

/// Light ink over the image at alpha `a`.
fn ink(a: u8) -> ColorRgba {
    optics().text.primary.with_alpha(a)
}

/// Dark glass over the image at alpha `a`.
fn shade(a: u8) -> ColorRgba {
    optics().surface.canvas.with_alpha(a)
}

/// Centers children on both axes.
pub(super) fn centered(style: TypedStyle) -> TypedStyle {
    style.flex_col().align_items(FlexAlign::Center).justify_content(FlexJustify::Center)
}

fn fill() -> TypedStyle {
    TypedStyle::new()
        .position_absolute()
        .inset_top_px(0.0)
        .inset_left_px(0.0)
        .width_pct(100.0)
        .height_pct(100.0)
}

/// Translucent dark capsule used for every label over the image.
fn glass_chip() -> TypedStyle {
    TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .gap(6.0)
        .height_px(24.0)
        .padding_xy(10.0, 0.0)
        .radius(999.0)
        .bg(shade(115))
        .border(1.0, ink(28))
}

fn picture_layer(picture: SvgPicture) -> Node {
    Node::new()
        .with(table_effect(move || (), move |tx, node, ()| {
            tx.edit::<Svg>(node).picture(Some(&picture));
        }))
        .style(fill().pointer_events_none())
}

/// The session's video, mirrored for user-facing cameras by the host.
fn preview(stage: LocalSignal<Stage>) -> Node {
    Node::new()
        .test_id("camera-stage-preview")
        .with(table_effect(
            move || stage.with(|s| s.session),
            |tx, node, &session| {
                tx.edit::<CameraPreviewTable>(node)
                    .session_id(session)
                    .fit(CameraResizeMode::Cover)
                    .mirror(CameraMirrorMode::Auto);
            },
        ))
        .style(|| fill().bg(shade(255)))
}

fn status_chip(stage: LocalSignal<Stage>) -> Node {
    let dot = Node::new().style(move || {
        let live = stage.with(Stage::is_live);
        TypedStyle::new()
            .width_px(7.0)
            .height_px(7.0)
            .radius(999.0)
            .flex_shrink(0.0)
            .bg(if live { optics().status.danger.solid } else { ink(110) })
    });
    let label = Text(move || {
        stage.with(|s| match s.phase {
            Phase::Idle => "Demo preview".to_owned(),
            Phase::Requesting => "Connecting…".to_owned(),
            Phase::Live => match s.current() {
                Some(d) => format!("Live · {}", d.name),
                None => "Live".to_owned(),
            },
            Phase::Blocked(_) => "Camera off".to_owned(),
            Phase::Stopped => "Stopped".to_owned(),
        })
    })
    .test_id("camera-stage-status")
    .style(|| text(11.5, 600, ink(235)).letter_spacing(0.1).max_width_px(260.0));
    Node::new().style(glass_chip).child(dot).child(label)
}

/// Zoom stops between the device's range ends (`.5×`, `1×`, `2×`, … like a phone camera).
/// Two to four stops: the range ends, the neutral (1×) lens and its 2× / 5×, one per label.
fn zoom_stops(stage: &Stage) -> Vec<f32> {
    let Some(d) = stage.current().filter(|d| d.zooms()) else { return Vec::new() };
    let base = if d.neutral_zoom > 0.0 { d.neutral_zoom } else { d.min_zoom.max(1.0) };
    let mut stops = vec![d.min_zoom, base, base * 2.0, base * 5.0, d.max_zoom];
    stops.retain(|z| *z >= d.min_zoom && *z <= d.max_zoom);
    stops.sort_by(f32::total_cmp);
    stops.dedup_by(|a, b| zoom_label(*a) == zoom_label(*b));
    match stops.len() {
        0 | 1 => Vec::new(),
        5 => {
            stops.remove(3);
            stops
        }
        _ => stops,
    }
}

fn zoom_label(z: f32) -> String {
    if z < 1.0 { format!("{:.1}×", z).trim_start_matches('0').to_owned() } else { format!("{}×", (z * 10.0).round() / 10.0) }
}

fn zoom_bar(stage: LocalSignal<Stage>, camera: Camera) -> AnyView {
    AnyView::new(Match::new(
        move || stage.with(zoom_stops).iter().map(|z| z.to_bits()).collect::<Vec<u32>>(),
        move |bits: &Vec<u32>| {
            let chips: Vec<AnyView> = bits
                .iter()
                .map(|&b| {
                    let z = f32::from_bits(b);
                    let cam = camera.clone();
                    let active = move || stage.with(|s| (s.zoom - z).abs() < 0.05);
                    AnyView::new(
                        Node::new()
                            .test_id(format!("camera-stage-zoom-{}", zoom_label(z)))
                            .on_press(move |_| cam.set_zoom(z))
                            .style(move || {
                                let on = active();
                                centered(TypedStyle::new())
                                    .width_px(34.0)
                                    .height_px(34.0)
                                    .radius(999.0)
                                    .bg(shade(if on { 150 } else { 90 }))
                                    .border(1.0, ink(if on { 90 } else { 30 }))
                            })
                            .child(Text(zoom_label(z)).style(move || {
                                text(11.0, 700, if active() { optics().status.warning.text } else { ink(230) })
                            })),
                    )
                })
                .collect();
            Node::new().style(TypedStyle::new().flex_row().gap(6.0)).children(chips)
        },
    ))
}

fn cta(stage: LocalSignal<Stage>, camera: Camera) -> Node {
    let label = move || if stage.with(|s| s.phase == Phase::Stopped) { "Restart camera" } else { "Enable camera" };
    Node::new()
        .style(TypedStyle::new().flex_col().align_items(FlexAlign::Center).gap(8.0))
        .child(
            Button::new()
                .test_id("camera-stage-enable")
                .variant(ButtonVariant::Primary)
                .size(ButtonSize::Md)
                .on_press(move |_| camera.enable())
                .nv_style(TypedStyle::new().radius(999.0).padding_xy(18.0, 0.0).gap(8.0))
                .children(
                    Node::new()
                        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0))
                        .child(icon(art::CAMERA, 16.0, |t| t.text.on_accent))
                        .child(Text(label)),
                ),
        )
        .child(
            Text("Frames stay on this device.")
                .style(|| text(11.5, 500, ink(170)).text_align(TextAlign::Center)),
        )
}

fn waiting() -> Node {
    Node::new()
        .test_id("camera-stage-waiting")
        .style(|| glass_chip().height_px(32.0).padding_xy(14.0, 0.0))
        .child(Node::new().style(|| TypedStyle::new().width_px(7.0).height_px(7.0).radius(999.0).bg(optics().status.warning.solid)))
        .child(Text("Waiting for camera access…").style(|| text(12.5, 600, ink(235))))
}

fn blocked_plate(stage: LocalSignal<Stage>, camera: Camera) -> Node {
    let copy = move || stage.with(|s| match s.phase {
        Phase::Blocked(b) => b.copy(),
        _ => ("", String::new()),
    });
    Node::new()
        .test_id("camera-stage-blocked")
        .style(|| {
            TypedStyle::new()
                .flex_col()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .max_width_px(300.0)
                .margin_xy(16.0, 0.0)
                .padding(16.0)
                .radius(14.0)
                .bg(shade(170))
                .border(1.0, ink(30))
        })
        .child(Text(move || copy().0).test_id("camera-stage-blocked-title").style(|| text(14.0, 650, ink(245))))
        .child(
            Text(move || copy().1)
                .test_id("camera-stage-blocked-body")
                .style(|| text(12.5, 450, ink(190)).text_align(TextAlign::Center).line_height_px(18.0)),
        )
        .child(
            Node::new().style(TypedStyle::new().padding_top(6.0)).child(
                Button::new()
                    .test_id("camera-stage-retry")
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .on_press(move |_| camera.enable())
                    .nv_style(TypedStyle::new().radius(999.0).padding_xy(14.0, 0.0))
                    .children(
                        Node::new()
                            .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0))
                            .child(icon(art::RETRY, 14.0, |t| t.text.primary))
                            .child(Text("Retry")),
                    ),
            ),
        )
}

/// What sits over the lower part of the frame in each phase.
#[derive(Clone, Copy, PartialEq)]
enum Lower {
    Cta,
    Waiting,
    Zoom,
    Blocked,
}

pub(super) fn viewfinder(stage: LocalSignal<Stage>, camera: Camera) -> Node {
    let live = move || stage.with(Stage::is_live);
    let lower = move || {
        stage.with(|s| match s.phase {
            Phase::Idle | Phase::Stopped => Lower::Cta,
            Phase::Requesting => Lower::Waiting,
            Phase::Live => Lower::Zoom,
            Phase::Blocked(_) => Lower::Blocked,
        })
    };
    let cam = camera.clone();
    let lower_view = Match::new(lower, move |which: &Lower| {
        let (content, middle) = match which {
            Lower::Cta => (AnyView::new(cta(stage, cam.clone())), false),
            Lower::Waiting => (AnyView::new(waiting()), false),
            Lower::Zoom => (zoom_bar(stage, cam.clone()), false),
            Lower::Blocked => (AnyView::new(blocked_plate(stage, cam.clone())), true),
        };
        let place = if middle {
            centered(fill())
        } else {
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(18.0)
                .flex_col()
                .align_items(FlexAlign::Center)
        };
        Node::new().style(place).child(content)
    });

    Node::new()
        .test_id("camera-stage-viewfinder")
        .style(|| {
            // The page theme's hairline keeps the frame's edge when the page is as dark as it.
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .aspect_ratio(4.0 / 3.0)
                .flex_shrink(0.0)
                .radius(12.0)
                .border(1.0, use_theme().border.default)
                .overflow_clip()
                .radial_gradient(
                    0.5,
                    0.42,
                    1.0,
                    vec![
                        GradientStop::new(0.0, optics().surface.overlay),
                        GradientStop::new(0.6, optics().surface.base),
                        GradientStop::new(1.0, optics().surface.canvas),
                    ],
                )
        })
        .child(Show::new(live, move || preview(stage)))
        // Keyed on the colors too, so a theme switch redraws the overlay art.
        .child(Match::new(
            move || {
                let optics = optics();
                (live(), optics.text.primary, optics.status.warning.text)
            },
            |&(on, ink, accent): &(bool, ColorRgba, ColorRgba)| {
                picture_layer(if on { art::live_overlay(ink, accent) } else { art::idle_overlay(ink) })
            },
        ))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(14.0)
                        .inset_left_px(48.0)
                        .inset_right_px(48.0)
                        .flex_row()
                        .justify_content(FlexJustify::Center)
                        .align_items(FlexAlign::Center),
                )
                .child(status_chip(stage)),
        )
        .child(lower_view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playgrounds::camera_stage::model::Device;
    use nativeview_camera::{CameraLensKind, CameraPosition};

    fn stops(min: f32, neutral: f32, max: f32) -> Vec<String> {
        let device = Device {
            id: "cam".into(),
            name: "Camera".into(),
            position: CameraPosition::Back,
            lens_kind: CameraLensKind::Wide,
            min_zoom: min,
            max_zoom: max,
            neutral_zoom: neutral,
            min_exposure_bias: -2.0,
            max_exposure_bias: 2.0,
            has_torch: false,
            has_flash: false,
            is_multi_cam: false,
        };
        let stage = Stage { devices: vec![device], ..Stage::default() };
        zoom_stops(&stage).into_iter().map(zoom_label).collect()
    }

    #[test]
    fn zoom_stops_keep_both_range_ends_and_unique_labels() {
        assert_eq!(stops(0.5, 1.0, 10.0), [".5×", "1×", "2×", "10×"]);
        assert_eq!(stops(1.0, 1.0, 3.0), ["1×", "2×", "3×"]);
        assert_eq!(stops(1.0, 1.0, 1.04), Vec::<String>::new(), "no real range: no zoom bar");
        assert_eq!(stops(1.0, 0.0, 4.0), ["1×", "2×", "4×"], "a missing neutral zoom falls back to 1×");
        assert_eq!(stops(1.0, 1.0, 2.04), ["1×", "2×"], "stops that read alike collapse");
    }
}
