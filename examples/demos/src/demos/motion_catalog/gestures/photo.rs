//! An edge gesture scrubs one progress value. Dimming, opacity and travel all
//! derive from that clock, including while its release spring is interrupted.

use nativeview_gestures::ScreenEdge;
use nativeview_motion::projection::ProjectionCommand;
use nativeview_motion::value::{use_motion_value, with_timing};
use nativeview_motion::{
    EasingCurve, EdgeSwipeScrubConfig, EdgeSwipeScrubController, Key64, NodeMotionExt,
};
use nativeview_reactive::{LocalSignal, StoredValue};
use nativeview_tables::tables::{AriaRole, AriaTriState, TouchAction};
use nativeview_view::{AriaProps, KeyedRemount, Text, use_node_rect, use_node_ref};

use super::*;

const LAKE: &[u8] = include_bytes!("../../../../../nativeview-docs-site/assets/media/lake.jpg");
const FADE_MS: u32 = 160;

#[derive(Clone, Copy)]
struct Viewer {
    progress: MotionValue,
    open: LocalSignal<bool>,
    static_image: LocalSignal<bool>,
    /// The contact on the edge steers the photo. It stops to when anything else moves the photo.
    scrubbing: StoredValue<bool>,
}

impl Viewer {
    // A host can switch the arena preference independently of the style environment.
    // Only the image changes its bindings. The active recognizer keeps its contact.
    fn refresh_preference(self) -> bool {
        let next = reduced(self.progress);
        if self.static_image.peek() != next {
            self.static_image.set(next);
        }
        next
    }

    fn finish(self, dismiss: bool, velocity: Option<f32>) {
        self.scrubbing.set(false);
        self.open.set(!dismiss);
        let target = if dismiss { 1.0 } else { 0.0 };
        let animation = if self.refresh_preference() {
            with_timing(target, FADE_MS, EasingCurve::EaseOut).reduced_motion_instant(false)
        } else {
            let spring = with_spring(target, SpringSpec::snappy());
            match velocity {
                Some(v) => spring.with_velocity(v),
                None => spring,
            }
        };
        self.progress.animate(animation);
    }

    fn key(self, key: &str) -> bool {
        let dismiss = match key {
            "Enter" | " " => self.open.peek(),
            "Escape" if self.open.peek() => true,
            "ArrowRight" | "ArrowLeft" => (key == "ArrowRight") != use_style_env().is_rtl,
            _ => return false,
        };
        self.finish(dismiss, None);
        true
    }

    fn layers(self, width: f32, rtl: bool) -> Node {
        let edge = if rtl {
            ScreenEdge::RIGHT
        } else {
            ScreenEdge::LEFT
        };
        // The recognizer works in surface coordinates. The hit strip below limits
        // activation to this card's leading edge, even in a scrolled column.
        let config = EdgeSwipeScrubConfig::new(Key64::of("lake"), edge)
            .margin_dp(f32::MAX)
            .travel_dp(width);
        let controller = EdgeSwipeScrubController::new(config).start_progress(move || {
            let open = self.open.is_alive() && self.open.peek();
            if open {
                self.scrubbing.set(true);
                self.refresh_preference();
                self.progress.get()
            } else {
                0.0
            }
        });
        let scrub = move |cmd| {
            if !self.scrubbing.try_with(|on| *on).unwrap_or(false) {
                return;
            }
            match cmd {
                ProjectionCommand::Scrub { progress, .. } => self.progress.set(progress),
                ProjectionCommand::ReleaseProgress {
                    progress_per_s,
                    commit,
                    ..
                } => self.finish(commit, Some(progress_per_s)),
                _ => {}
            }
        };
        let dim = mapped(self.progress, [0.0, 1.0], [0.84, 0.0]);
        Node::new()
            .style(fill())
            .child(
                Node::new()
                    .test_id("photo-dim")
                    .style(fill().bg(BLACK).pointer_events_none())
                    .motion_opacity(dim),
            )
            .child(KeyedRemount::new(
                move || self.static_image.get() || use_style_env().reduced_motion,
                move |&stationary| {
                    let image = Node::new()
                        .test_id("photo-image")
                        .aria(AriaProps::new().hidden(move || !self.open.get()))
                        .style(
                            fill()
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::FlexEnd)
                                .padding(12.0)
                                .radius(18.0)
                                .overflow_clip()
                                .pointer_events_none(),
                        )
                        .child(artwork(LAKE))
                        .child(
                            Node::new()
                                .test_id("photo-hint")
                                .aria(AriaProps::new().hidden(move || !self.open.get()))
                                .style(pill().position_relative())
                                .child(
                                    Text(if rtl {
                                        "Swipe from right"
                                    } else {
                                        "Swipe from left"
                                    })
                                    .style(caption()),
                                ),
                        );
                    if stationary {
                        image.motion_opacity(mapped(self.progress, [0.0, 1.0], [1.0, 0.0]))
                    } else {
                        let travel = if rtl { -width } else { width };
                        image
                            .motion_scale(mapped(self.progress, [0.0, 1.0], [1.0, 0.72]))
                            .motion_x(mapped(self.progress, [0.0, 1.0], [0.0, travel]))
                    }
                },
            ))
            .child(
                Node::new()
                    .test_id("photo-edge")
                    .style(move || {
                        let strip = TypedStyle::new()
                            .position_absolute()
                            .inset_top_px(0.0)
                            .height_pct(100.0)
                            .width_px(TARGET)
                            .touch_action(TouchAction::PAN_Y);
                        let strip = if rtl {
                            strip.inset_right_px(0.0)
                        } else {
                            strip.inset_left_px(0.0)
                        };
                        if self.open.get() {
                            strip
                        } else {
                            strip.pointer_events_none()
                        }
                    })
                    .edge_swipe_scrub_with(controller, scrub),
            )
    }
}

pub(crate) fn photo() -> Node {
    let progress = use_motion_value(0.0);
    let viewer = Viewer {
        progress,
        static_image: LocalSignal::new(reduced(progress)),
        open: LocalSignal::new(true),
        scrubbing: StoredValue::new(false),
    };
    let slot = use_node_ref();
    let bounds = use_node_rect(slot);
    keyboard(Node::new().node_ref(slot).test_id("mc-photo"), move |key| {
        viewer.key(key)
    })
    .aria(
        AriaProps::new()
            .role(AriaRole::Button)
            .label(move || {
                if viewer.open.get() {
                    "Close lake photo"
                } else {
                    "Open lake photo"
                }
            })
            .expanded(move || AriaTriState::from(viewer.open.get())),
    )
    .style(|| {
        interactive(
            frame()
                .justify(FlexJustify::Center)
                .align(FlexAlign::Center)
                .gap(10.0),
        )
    })
    .on_press(move |_| viewer.finish(viewer.open.peek(), None))
    .child(
        Node::new()
            .style(
                TypedStyle::new()
                    .position_relative()
                    .width_px(80.0)
                    .height_px(80.0)
                    .radius(16.0)
                    .overflow_clip(),
            )
            .child(artwork(LAKE)),
    )
    .child(Text("Open lake photo").style(|| caption().color(use_theme().text.primary)))
    .child(KeyedRemount::new(
        move || {
            let env = use_style_env();
            (
                bounds.get().map_or(HEIGHT, |r| r.width.max(1.0)).round() as u32,
                env.is_rtl,
            )
        },
        move |&(width, rtl)| viewer.layers(width as f32, rtl),
    ))
}
