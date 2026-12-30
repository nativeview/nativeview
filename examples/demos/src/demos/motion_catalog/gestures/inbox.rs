//! Each row can reveal or directly apply its trailing action. Only a
//! deliberate release can mark a message, even after crossing the threshold.

use nativeview_motion::value::use_motion_value;
use nativeview_motion::{DragAxis, DragConfig, DragController, NodeMotionExt};
use nativeview_reactive::LocalSignal;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, AriaTriState, TouchAction};
use nativeview_view::{AriaProps, KeyedRemount, Text, table_effect, use_node_rect, use_node_ref};

use super::*;

const MESSAGES: [(&str, &str, ColorRgba); 3] = [
    ("Amira", "Boarding passes", ColorRgba::rgb(110, 82, 189)),
    ("Luca", "Cabin keys", ColorRgba::rgb(10, 119, 108)),
    ("June", "Northern lights", ColorRgba::rgb(163, 74, 34)),
];
const ROW: f32 = HEIGHT / MESSAGES.len() as f32;
// Park the avatar outside the clip while leaving both text lines inset.
const SIDE: f32 = 16.0;
const AVATAR: f32 = 36.0;
const GAP: f32 = 12.0;
const REVEAL: f32 = SIDE + AVATAR + GAP - 8.0;
const FULL_SWIPE: f32 = 2.0 / 3.0;
const BLUE: ColorRgba = ColorRgba::rgb(30, 94, 203);

#[derive(Clone, Copy)]
struct Inbox {
    offsets: [MotionValue; MESSAGES.len()],
    open: LocalSignal<Option<usize>>,
    read: LocalSignal<[bool; MESSAGES.len()]>,
    reveal: f32,
}

impl Inbox {
    fn select(self, row: Option<usize>) {
        if let Some(old) = self.open.peek()
            && Some(old) != row
        {
            settle(self.offsets[old], 0.0);
        }
        self.open.set(row);
    }

    fn commit(self, i: usize) {
        self.read.with_mut(|flags| flags[i] = !flags[i]);
        self.select(None);
    }

    fn key(self, i: usize, key: &str) -> bool {
        let open = self.open.peek() == Some(i);
        match key {
            "Enter" | " " if open => self.commit(i),
            "Enter" | " " => self.show(i),
            "Escape" => {
                if !open {
                    return false;
                }
                self.select(None);
            }
            "ArrowLeft" | "ArrowRight" => {
                if (key == "ArrowRight") == (self.reveal > 0.0) {
                    self.show(i);
                } else {
                    self.select(None);
                }
            }
            _ => return false,
        }
        true
    }

    fn show(self, i: usize) {
        self.select(Some(i));
        settle(self.offsets[i], self.reveal);
    }

    fn row(self, i: usize) -> Node {
        let (sender, subject, color) = MESSAGES[i];
        let offset = self.offsets[i];
        let rtl = self.reveal > 0.0;
        let slot = use_node_ref();
        let bounds = use_node_rect(slot);
        let direction = self.reveal.signum();
        let config = DragConfig::new()
            .axis(DragAxis::X)
            .bounds_x(0.0, direction * f32::INFINITY)
            .elastic_viewport(REVEAL)
            .snap_points_x([0.0, self.reveal]);
        let drag = DragController::new(config, offset, use_motion_value(0.0))
            .on_move(move |state| {
                if !self.open.is_alive() {
                    return;
                }
                if state.x * direction > 0.0 {
                    if self.open.peek() != Some(i) {
                        self.select(Some(i));
                    }
                } else if self.open.peek() == Some(i) {
                    self.open.set(None);
                }
            })
            .on_end(move |state| {
                if !self.open.is_alive() {
                    return;
                }
                if state.cancelled {
                    if self.open.peek() == Some(i) {
                        self.select(None);
                    } else if state.target_x != 0.0 {
                        settle(offset, 0.0);
                    }
                } else if state.target_x == 0.0 {
                    if self.open.peek() == Some(i) {
                        self.open.set(None);
                    }
                } else if bounds.peek().is_some_and(|rect| {
                    rect.width > 0.0 && state.x * direction >= (rect.width * FULL_SWIPE).max(REVEAL)
                }) {
                    self.commit(i);
                } else {
                    if self.open.peek() != Some(i) {
                        self.select(Some(i));
                    }
                    if reduced(offset) {
                        offset.set(self.reveal);
                    }
                }
            });
        let action = move || if self.read.get()[i] { "Unread" } else { "Read" };
        let open = move || self.open.get() == Some(i);
        let button = Node::new()
            .test_id(format!("inbox-action-{i}"))
            .with(table_effect(open, |tx, node, &is_open| {
                tx.edit::<Interaction>(node)
                    .focusable(is_open)
                    .tab_index(is_open.then_some(0));
            }))
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let ev = cx.event();
                if ev.repeat() && matches!(ev.key(), "Enter" | " ") {
                    cx.prevent_default();
                    return;
                }
                let handled = match ev.key() {
                    "Enter" | " " if self.open.peek() == Some(i) => {
                        self.commit(i);
                        true
                    }
                    "Escape" if self.open.peek() == Some(i) => {
                        self.select(None);
                        true
                    }
                    _ => false,
                };
                if handled {
                    cx.stop_propagation();
                    cx.prevent_default();
                }
            })
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .label(move || format!("Mark {sender} as {}", action().to_lowercase()))
                    .hidden(move || !open()),
            )
            .style(move || {
                let st = TypedStyle::col()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .height_px(ROW)
                    .width_px(REVEAL)
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::Center)
                    .cursor(CursorKind::Pointer)
                    .on_focus_visible_with(|p| p.outline(2.0, WHITE).outline_offset(-3.0));
                let st = if rtl {
                    st.inset_left_px(0.0)
                } else {
                    st.inset_right_px(0.0)
                };
                if open() { st } else { st.pointer_events_none() }
            })
            .on_press(move |_| {
                if self.open.peek() == Some(i) {
                    self.commit(i);
                }
            })
            .child(Text(action).style(caption()));
        let front = keyboard(Node::new().test_id(format!("inbox-row-{i}")), move |key| {
            self.key(i, key)
        })
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(move || {
                    let is_read = self.read.get()[i];
                    let next = if open() {
                        if is_read {
                            "Mark as unread"
                        } else {
                            "Mark as read"
                        }
                    } else {
                        "Show action"
                    };
                    format!(
                        "{sender}, {subject}, {}. {next}",
                        if is_read { "read" } else { "unread" },
                    )
                })
                .expanded(move || AriaTriState::from(open())),
        )
        .style(move || {
            let theme = use_theme();
            interactive(
                TypedStyle::row()
                    .direction(if rtl {
                        LayoutDirection::Rtl
                    } else {
                        LayoutDirection::Ltr
                    })
                    .position_relative()
                    .width_pct(100.0)
                    .height_px(ROW)
                    .align(FlexAlign::Center)
                    .padding_x(SIDE)
                    .gap(GAP)
                    .bg(theme.surface.raised)
                    .border_bottom_width(if i + 1 == MESSAGES.len() { 0.0 } else { 1.0 })
                    .border_bottom_color(theme.border.default)
                    .touch_action(TouchAction::PAN_Y),
            )
        })
        .drag_with(drag)
        .on_press(move |_| {
            if self.open.peek() == Some(i) {
                self.select(None);
            } else {
                self.show(i);
            }
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::col()
                        .width_px(AVATAR)
                        .height_px(AVATAR)
                        .flex_shrink(0.0)
                        .radius(AVATAR / 2.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::Center)
                        .bg(color),
                )
                .child(Text(sender.chars().take(1).collect::<String>()).style(caption())),
        )
        .child(
            Node::new()
                .style(TypedStyle::col().flex_grow(1.0).min_width_px(0.0).gap(4.0))
                .child(
                    Text(sender)
                        .test_id(format!("inbox-sender-{i}"))
                        .style(move || {
                            TypedStyle::new()
                                .font_size(14.0)
                                .font_weight(if self.read.get()[i] { 400 } else { 600 })
                                .color(use_theme().text.primary)
                        }),
                )
                .child(Text(subject).style(|| {
                    TypedStyle::new()
                        .font_size(12.0)
                        .color(use_theme().text.secondary)
                })),
        )
        .child(
            Node::new()
                .test_id(format!("inbox-unread-{i}"))
                .style(
                    TypedStyle::new()
                        .width_px(8.0)
                        .height_px(8.0)
                        .radius(4.0)
                        .bg(BLUE),
                )
                .opacity(move || if self.read.get()[i] { 0.0 } else { 1.0 }),
        );
        Node::new()
            .node_ref(slot)
            .style(
                TypedStyle::col()
                    .position_relative()
                    .width_pct(100.0)
                    .height_px(ROW)
                    .overflow_clip()
                    .bg(BLUE),
            )
            .child(button)
            .child(front)
    }
}

pub(crate) fn inbox() -> Node {
    let read = LocalSignal::new([false; MESSAGES.len()]);
    Node::new()
        .test_id("mc-inbox")
        .style(frame)
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label("Travel inbox"),
        )
        .child(KeyedRemount::new(
            || use_style_env().is_rtl,
            move |&rtl| {
                let inbox = Inbox {
                    offsets: std::array::from_fn(|_| use_motion_value(0.0)),
                    open: LocalSignal::new(None),
                    read,
                    reveal: if rtl { REVEAL } else { -REVEAL },
                };
                (0..MESSAGES.len())
                    .map(|i| inbox.row(i))
                    .collect::<Vec<_>>()
            },
        ))
}
