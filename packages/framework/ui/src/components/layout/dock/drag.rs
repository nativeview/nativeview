//! Taking a panel to another place, with the pointer or with the keyboard, and the preview of where it will be.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_primitives::live_region;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, PointerEvents};
use nativeview_view::{AriaProps, Node, Show, Text, View};

use crate::theme::{use_theme, with_alpha};

use super::DockCx;
use super::layout::{DockLayoutGeometry, DockRect};
use super::node::{DockGroupId, DockZone};
use super::state::DockTreeState;

/// Where a dragged panel goes when it is let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockDropTarget {
    /// Group under the pointer, or chosen with the keyboard.
    pub group: DockGroupId,
    /// Zone of that group.
    pub zone: DockZone,
    /// The place that the group of the panel has after the drop.
    pub rect: DockRect,
}

impl DockDropTarget {
    /// What a drop of `panel` into `zone` of `group` does. `None` when it does nothing.
    ///
    /// The drop is tried on a copy: the group that the panel leaves may go, and pixel minimums count.
    pub(super) fn of<K: Clone + Eq + 'static>(
        state: &DockTreeState<K>,
        geometry: &DockLayoutGeometry,
        panel: &K,
        group: DockGroupId,
        zone: DockZone,
    ) -> Option<Self> {
        let (source, _) = state.find_panel(panel)?;
        if source == group && zone == DockZone::Center {
            return None;
        }
        let mut next = state.clone();
        if !next.move_panel(panel, group, zone) {
            return None;
        }
        let (now_in, _) = next.find_panel(panel)?;
        let rect = DockLayoutGeometry::of(&next, geometry.viewport).group(now_in)?.rect;
        Some(Self { group, zone, rect })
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
            .find_map(|(group, zone)| Self::of(state, geometry, panel, group, zone))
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
        let try_at = |group, zone| Self::of(state, geometry, panel, group, zone);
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
        let is_spine = |group| geometry.group(group).is_some_and(|group| group.spine.is_some());
        for _ in 0..=geometry.groups.len() * 3 {
            // A spine has no sides.
            if zone == toward || is_spine(group) {
                group = geometry.neighbour(group, toward)?;
                zone = opposite;
            } else if zone == opposite {
                zone = DockZone::Center;
            } else {
                zone = toward;
            }
            if let Some(next) = try_at(group, if is_spine(group) { DockZone::Center } else { zone }) {
                return Some(next);
            }
        }
        None
    }
}

/// A panel on its way to another place.
#[derive(Debug, Clone, PartialEq)]
pub struct DockDragSession<K> {
    /// The panel.
    pub panel_id: K,
    /// Where it goes if it is let go now.
    pub target: Option<DockDropTarget>,
    /// Whether the keyboard moves it, and not a pointer.
    pub is_keyboard: bool,
    /// What is under the pointer, also when the panel cannot go there.
    pub(super) hit: Option<(DockGroupId, DockZone)>,
}

/// The place that a dragged panel gets, and what screen readers say about it.
pub(super) fn drop_preview<K: Clone + Eq + 'static>(cx: DockCx<K>) -> (impl View, impl View) {
    let target = move || cx.dock.drag.with(|drag| drag.as_ref().and_then(|drag| drag.target));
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
        move || target().is_some(),
        move || {
            let id = cx.id(format_args!("drop-preview"));
            Node::new()
                .debug_id(id.clone())
                .test_id(id)
                .data_slot("dock-drop-preview")
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let theme = use_theme();
                    cx.place(target().map_or(DockRect::ZERO, |target| target.rect))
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
