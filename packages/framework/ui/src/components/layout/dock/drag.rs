//! Taking a panel to another place, with the pointer or with the keyboard, and the preview of where it will be.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_primitives::live_region;
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, PointerEvents};
use nativeview_view::{AriaProps, Node, Show, Text, View};

use crate::theme::{use_theme, with_alpha};

use super::DockCx;
use super::layout::{DockLayoutGeometry, DockRect, DockViewport};
use super::node::{DockGroupId, DockZone};
use super::state::DockTreeState;

/// Where a dragged panel goes when it is let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockDropTarget {
    /// Group under the pointer, or chosen with the keyboard.
    pub group: DockGroupId,
    /// Zone of that group.
    pub zone: DockZone,
}

impl DockDropTarget {
    /// What a drop of `panel` into `zone` of `group` does. `None` when it does nothing.
    fn of<K: Clone + Eq + 'static>(
        state: &DockTreeState<K>,
        panel: &K,
        group: DockGroupId,
        zone: DockZone,
    ) -> Option<Self> {
        // A spine has no sides.
        let zone = if state.is_group_collapsed(group) { DockZone::Center } else { zone };
        let target = Self { group, zone };
        target.after(state, panel).map(|_| target)
    }

    /// The layout after a drop of `panel`, tried on a copy. `None` when the drop does nothing.
    fn after<K: Clone + Eq + 'static>(self, state: &DockTreeState<K>, panel: &K) -> Option<DockTreeState<K>> {
        let (source, _) = state.find_panel(panel)?;
        if source == self.group && self.zone == DockZone::Center {
            return None;
        }
        let mut next = state.clone();
        next.move_panel(panel, self.group, self.zone).then_some(next)
    }

    /// The place that the group of `panel` has after the drop: the group that it leaves may go, and pixel minimums
    /// count.
    pub(super) fn rect<K: Clone + Eq + 'static>(
        self,
        state: &DockTreeState<K>,
        viewport: DockViewport,
        panel: &K,
    ) -> Option<DockRect> {
        let next = self.after(state, panel)?;
        let (now_in, _) = next.find_panel(panel)?;
        DockLayoutGeometry::of(&next, viewport).group(now_in).map(|group| group.rect)
    }

    /// The first target to offer for the keyboard: beside another group, or else beside the rest of its own.
    pub(super) fn first<K: Clone + Eq + 'static>(
        state: &DockTreeState<K>,
        geometry: &DockLayoutGeometry,
        panel: &K,
    ) -> Option<Self> {
        let (source, _) = state.find_panel(panel)?;
        let seen = || geometry.groups.iter().filter(|g| g.visible).map(|g| g.group_id);
        let others = seen().filter(|&id| id != source).map(|id| (id, DockZone::Center));
        let own = [DockZone::Right, DockZone::Left, DockZone::Bottom, DockZone::Top];
        others
            .chain(own.into_iter().map(|zone| (source, zone)))
            .find_map(|(group, zone)| Self::of(state, panel, group, zone))
    }

    /// The target after `key`: an arrow goes to that side of the group, from there on to the next group, and from the
    /// opposite side to the middle. Tab goes through the groups. `None` for other keys, and where nothing follows.
    pub(super) fn step<K: Clone + Eq + 'static>(
        self,
        state: &DockTreeState<K>,
        geometry: &DockLayoutGeometry,
        panel: &K,
        key: &str,
        backward: bool,
    ) -> Option<Self> {
        let try_at = |group, zone| Self::of(state, panel, group, zone);
        if key == "Tab" {
            let count = geometry.groups.len();
            let at = geometry.groups.iter().position(|g| g.group_id == self.group)?;
            return (1..=count).find_map(|by| {
                let next = geometry.groups[(at + if backward { count - by } else { by }) % count];
                next.visible.then(|| try_at(next.group_id, DockZone::Center))?
            });
        }
        let toward = match key {
            "ArrowLeft" => DockZone::Left,
            "ArrowRight" => DockZone::Right,
            "ArrowUp" => DockZone::Top,
            "ArrowDown" => DockZone::Bottom,
            _ => return None,
        };
        let opposite = toward.opposite();
        let (mut group, mut zone) = (self.group, self.zone);
        // Places where a drop does nothing are passed over.
        for _ in 0..=geometry.groups.len() * 3 {
            if zone == toward || state.is_group_collapsed(group) {
                group = geometry.neighbour(group, toward)?;
                zone = opposite;
            } else if zone == opposite {
                zone = DockZone::Center;
            } else {
                zone = toward;
            }
            if let Some(next) = try_at(group, zone) {
                return Some(next);
            }
        }
        None
    }
}

/// A panel on its way to another place. It names the panel and the target. What they are follows from the layout, also
/// when that changes meanwhile.
#[derive(Debug, Clone, PartialEq)]
pub struct DockDragSession<K> {
    /// The panel.
    pub panel_id: K,
    /// Where it goes if it is let go now.
    pub target: Option<DockDropTarget>,
    /// Whether the keyboard moves it, and not a pointer.
    pub is_keyboard: bool,
    /// Where the pointer is, in the coordinates of the geometry.
    pub(super) at: (f32, f32),
    /// What is under the pointer, also when the panel cannot go there.
    pub(super) hit: Option<(DockGroupId, DockZone)>,
}

impl<K: Clone + Eq + 'static> DockDragSession<K> {
    pub(super) const fn new(panel_id: K, target: Option<DockDropTarget>, is_keyboard: bool) -> Self {
        Self { panel_id, target, is_keyboard, at: (f32::NAN, f32::NAN), hit: None }
    }

    /// Takes the pointer to `at`. Returns `false` when that changes nothing: it is within the same zone as before.
    pub(super) fn aim(&mut self, state: &DockTreeState<K>, geometry: &DockLayoutGeometry, at: (f32, f32)) -> bool {
        self.at = at;
        let hit = geometry.hit_test(at.0, at.1);
        let is_new = hit != self.hit;
        if is_new {
            self.hit = hit;
            self.target = hit.and_then(|(group, zone)| DockDropTarget::of(state, &self.panel_id, group, zone));
        }
        is_new
    }

    /// The same panel on its way in another layout: the keyboard keeps its target as long as there is one, the pointer
    /// means what is under it now. `None` when the panel is gone, or the keyboard has no place for it.
    pub(super) fn carried_over(mut self, state: &DockTreeState<K>, geometry: &DockLayoutGeometry) -> Option<Self> {
        state.find_panel(&self.panel_id)?;
        if self.is_keyboard {
            let kept = self.target.and_then(|to| DockDropTarget::of(state, &self.panel_id, to.group, to.zone));
            self.target = Some(kept.or_else(|| DockDropTarget::first(state, geometry, &self.panel_id))?);
        } else {
            (self.hit, self.target) = (None, None);
            self.aim(state, geometry, self.at);
        }
        Some(self)
    }
}

/// The place that a dragged panel gets, and what screen readers say about it.
pub(super) fn drop_preview<K: Clone + Eq + 'static>(cx: DockCx<K>) -> (impl View, impl View) {
    let target = move || cx.dock.drag.with(|drag| drag.as_ref().and_then(|drag| drag.target));
    let rect = Memo::new(move || cx.dock.drop_rect());
    let zone = move || {
        let zone = target()?.zone;
        let on_screen = if cx.rtl.get() { zone.mirrored() } else { zone };
        Some(cx.labels.with(|labels| labels.drop_zone_label(on_screen).to_owned()))
    };
    let says = move || -> Cow<'static, str> {
        let (Some(zone), Some(target)) = (zone(), target()) else {
            return Cow::Borrowed("");
        };
        let title = cx.dock.with_state(|state| {
            let group = state.group(target.group)?;
            group.panels.get(group.active).map(|panel| panel.title.clone())
        });
        title.map_or(Cow::Borrowed(""), |title| Cow::Owned(format!("{zone}: {title}")))
    };
    let preview = Show::new(
        move || rect.get().is_some(),
        move || {
            let id = cx.id(format_args!("drop-preview"));
            Node::new()
                .debug_id(id.clone())
                .test_id(id)
                .data_slot("dock-drop-preview")
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let theme = use_theme();
                    cx.place(rect.get().unwrap_or_default())
                        .flex_col()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .pointer_events(PointerEvents::None)
                        .z_index(1)
                        .border_width(2.0)
                        .border_color(theme.border.focus)
                        .border_radius(theme.radius.sm)
                        .background(with_alpha(theme.border.focus, 36))
                })
                .child(
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding_xy(theme.spacing.sm, theme.spacing.xs)
                                .border_radius(theme.radius.sm)
                                .background(theme.surface.raised)
                                .color(theme.text.primary)
                                .font_size(theme.typography.label.size)
                                .font_weight(600)
                        })
                        .child(Text(move || zone().unwrap_or_default())),
                )
        },
    );
    (preview, live_region(AriaLive::Polite, says))
}
