//! The bar between the two sides of a split of [`super::DockLayout`].

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Memo, ReadSignal, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::{StylePatchExt, TouchAction};
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, CursorKind, Display, PointerEvents, UserSelect,
};
use nativeview_view::{AriaProps, Node, View};

use crate::components::interactive::{InteractionProps, hover_bg};
use crate::components::pan::{PanEvent, PanNodeExt, PanPhase};
use crate::components::split_pane_state::{snap_ratio_to_detents, step_ratio_detents};
use crate::focus::Orientation;
use crate::theme::use_theme;

use super::{DockCx, with_inner_ring};
use super::layout::DockSplitLayout;
use super::node::{DockAction, DockSide, DockSplitId};

const SIDES: [DockSide; 2] = [DockSide::First, DockSide::Second];

/// Below this a pointer that is down on a divider has not moved it.
const MOVES_FROM_PX: f32 = 2.0;

/// A divider that a pointer holds, as it was when the pointer went down.
#[derive(Clone, Copy)]
pub(super) struct DividerDrag {
    pub split: DockSplitId,
    ratio: f32,
    side_px: [f32; 2],
    usable_px: f32,
    collapsed: [bool; 2],
}

impl<K: Clone + Eq + 'static> DockCx<K> {
    fn split(self, id: DockSplitId) -> Option<DockSplitLayout> {
        self.dock.geometry.with_untracked(|geometry| geometry.split(id).copied())
    }

    fn is_collapsed(self, id: DockSplitId, side: DockSide) -> bool {
        self.dock.with_state(|state| state.is_side_collapsed(id, side))
    }

    fn resize(self, id: DockSplitId, ratio: f32) {
        if self.dock.set_split_ratio(id, ratio)
            && let Some(ratio) = self.dock.split_ratio(id)
        {
            self.emit(DockAction::Resized { split: id, ratio });
        }
    }

    fn collapse_side(self, id: DockSplitId, side: DockSide, collapsed: bool) {
        let mut changed = Vec::new();
        self.dock.set_side_collapsed(id, side, collapsed, |group| changed.push(group));
        for group in changed {
            self.emit(DockAction::Collapsed { group, collapsed });
        }
    }

    fn reset_split(self, id: DockSplitId) {
        for side in SIDES {
            if self.is_collapsed(id, side) {
                self.collapse_side(id, side, false);
            }
        }
        if let Some(ratio) = self.dock.with_state(|state| state.split_at(id).map(|s| s.default_ratio)) {
            self.resize(id, ratio);
        }
    }

    fn hold_divider(self, id: DockSplitId) {
        self.dock.divider.set(self.split(id).map(|split| DividerDrag {
            split: id,
            ratio: self.dock.split_ratio(id).unwrap_or(split.effective_ratio),
            side_px: SIDES.map(|side| split.side_px(side)),
            usable_px: split.usable_px,
            collapsed: SIDES.map(|side| self.is_collapsed(id, side)),
        }));
    }

    /// Takes the held divider this far from where it was. `first` grows by it.
    fn drag_divider(self, by: f32) {
        let held = self.dock.divider.get();
        let Some((held, split)) = held.and_then(|held| Some((held, self.split(held.split)?))) else {
            return;
        };
        // The dock may have got another size in the meantime.
        let scale = if held.usable_px > 0.0 { split.usable_px / held.usable_px } else { 1.0 };
        let wanted = [held.side_px[0] * scale + by, held.side_px[1] * scale - by];
        let mut is_folded = false;
        for (side, px) in SIDES.into_iter().zip(wanted) {
            let (was, edge) = (self.is_collapsed(held.split, side), split.collapse_px(side));
            // Only one side can fold: the other one gets its space.
            let is = edge > 0.0 && px < edge && (was || !is_folded);
            if is != was {
                if is {
                    // It opens again with the size it had before the drag.
                    self.resize(held.split, held.ratio);
                }
                self.collapse_side(held.split, side, is);
            }
            is_folded |= is;
        }
        if !is_folded && let Some(split) = self.split(held.split).filter(|split| split.usable_px > 0.0) {
            let ratio = wanted[0] / split.usable_px;
            self.resize(held.split, ratio.max(split.min_ratio).min(split.max_ratio));
        }
    }

    /// Puts a held divider back. Returns `false` if there is none.
    pub(super) fn cancel_divider(self) -> bool {
        let Some(held) = self.dock.divider.get() else {
            return false;
        };
        self.dock.divider.set(None);
        for (side, was) in SIDES.into_iter().zip(held.collapsed) {
            if self.is_collapsed(held.split, side) != was {
                self.collapse_side(held.split, side, was);
            }
        }
        self.resize(held.split, held.ratio);
        true
    }

    fn snap_divider(self, id: DockSplitId) {
        let is_folded = SIDES.into_iter().any(|side| self.is_collapsed(id, side));
        let Some(split) = self.split(id).filter(|_| !is_folded) else {
            return;
        };
        let near = untrack(|| self.snap_tolerance_px.get());
        let now = split.effective_ratio;
        let snapped =
            self.detents.with(|detents| snap_ratio_to_detents(now, detents, near, split.usable_px));
        if snapped != now {
            self.resize(id, snapped.max(split.min_ratio).min(split.max_ratio));
        }
    }

    fn divider_key(self, id: DockSplitId, key: &str, shift: bool) -> bool {
        let Some(split) = self.split(id) else {
            return false;
        };
        let forward = match (split.orientation, self.logical_key(key)) {
            (Orientation::Horizontal, "ArrowRight") | (Orientation::Vertical, "ArrowDown") => true,
            (Orientation::Horizontal, "ArrowLeft") | (Orientation::Vertical, "ArrowUp") => false,
            (_, "Home" | "End") => {
                if !SIDES.into_iter().any(|side| self.is_collapsed(id, side)) {
                    self.resize(id, if key == "Home" { split.min_ratio } else { split.max_ratio });
                }
                return true;
            }
            (_, "Delete" | "Backspace") => {
                self.reset_split(id);
                return true;
            }
            _ => return false,
        };
        // A key that would make a folded side larger opens it, the other one does nothing.
        let (grows, shrinks) =
            if forward { (DockSide::First, DockSide::Second) } else { (DockSide::Second, DockSide::First) };
        if self.is_collapsed(id, grows) {
            self.collapse_side(id, grows, false);
        } else if !self.is_collapsed(id, shrinks) {
            let now = split.effective_ratio;
            let step = untrack(|| self.keyboard_step_ratio.get()).clamp(0.01, 0.25);
            let next = if shift {
                self.detents.with(|detents| step_ratio_detents(now, detents, forward)).unwrap_or(now)
            } else if forward {
                now + step
            } else {
                now - step
            };
            self.resize(id, next.max(split.min_ratio).min(split.max_ratio));
        }
        true
    }
}

/// The divider of the split `at`. One of another axis is another divider.
pub(super) fn divider<K: Clone + Eq + 'static>(
    cx: DockCx<K>,
    at: ReadSignal<(DockSplitId, Orientation)>,
) -> impl View {
    let (split_id, orientation) = at.peek();
    let is_horizontal = orientation == Orientation::Horizontal;
    let id = cx.id(format_args!("divider-{}", split_id.0));
    let layout = Memo::new(move || cx.dock.geometry.with(|geometry| geometry.split(split_id).copied()));
    let is_resizable = move || layout.get().is_some_and(|layout| layout.resizable);
    let percent = move |of: fn(&DockSplitLayout) -> f32| {
        layout.get().map(|layout| (of(&layout) * 100.0).round())
    };
    let is_moved = StoredValue::new(false);

    let aria = AriaProps::new()
        .role(AriaRole::Separator)
        .label(move || cx.labels.with(|labels| labels.resize_label(orientation).to_owned()))
        .controls(move || {
            cx.dock.structure_rev_signal().get();
            let first = cx.dock.with_state(|s| s.split_at(split_id).map(|split| split.first.first_group().id));
            first.map(|group| cx.id(format_args!("group-{}", group.0)))
        })
        .orientation(if is_horizontal { AriaOrientation::Vertical } else { AriaOrientation::Horizontal })
        .value_min(move || percent(|layout| layout.min_ratio))
        .value_max(move || percent(|layout| layout.max_ratio))
        .value_now(move || percent(|layout| layout.effective_ratio))
        .value_text(move || percent(|layout| layout.effective_ratio).map(|percent| format!("{percent}%")));

    Node::new()
        .debug_id(id.clone())
        .test_id(id)
        .data_slot("dock-divider")
        .aria(aria)
        .with(InteractionProps::new().focusable(is_resizable).tab_index(move || is_resizable().then_some(0i16)))
        .style(move || {
            let Some(layout) = layout.get().filter(|layout| layout.visible) else {
                return TypedStyle::new().display(Display::None);
            };
            let theme = use_theme();
            let style = cx.place(layout.divider_rect).background(theme.border.default);
            if !layout.resizable {
                return style.pointer_events(PointerEvents::None);
            }
            let (hover, held) = (hover_bg(&theme, theme.border.strong), theme.border.focus);
            with_inner_ring(style, &theme)
                .on_hover_with(|p| p.bg(hover))
                .on_active_with(|p| p.bg(held))
                .on_focus_visible_with(|p| p.bg(held))
                .capture_on_primary_down()
                .user_select(UserSelect::None)
                .touch_action(TouchAction::NONE)
                .cursor(if is_horizontal { CursorKind::ColResize } else { CursorKind::RowResize })
        })
        .on_pan(move |pan: PanEvent| {
            let (by, moved) = if is_horizontal {
                (if untrack(|| cx.rtl.get()) { -pan.total_dx } else { pan.total_dx }, pan.max_abs_dx)
            } else {
                (pan.total_dy, pan.max_abs_dy)
            };
            match pan.phase {
                PanPhase::Start => {
                    is_moved.set(false);
                    cx.hold_divider(split_id);
                }
                PanPhase::Move => {
                    if moved > MOVES_FROM_PX && by.is_finite() {
                        is_moved.set(true);
                        cx.drag_divider(by);
                    }
                }
                PanPhase::End => {
                    let is_held = cx.dock.divider.with(Option::is_some);
                    cx.dock.divider.set(None);
                    if is_held && is_moved.get() && !pan.alt {
                        cx.snap_divider(split_id);
                    }
                }
                PanPhase::Cancel => {
                    cx.cancel_divider();
                }
            }
        })
        .on_press(move |ev| {
            if !is_moved.get() && ev.event().click_count() >= 2 {
                cx.reset_split(split_id);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |ev_cx| {
            let ev = ev_cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() || cx.is_arranging() {
                return;
            }
            if cx.divider_key(split_id, ev.key(), ev.shift()) {
                ev_cx.prevent_default();
                ev_cx.stop_propagation();
            }
        })
}
