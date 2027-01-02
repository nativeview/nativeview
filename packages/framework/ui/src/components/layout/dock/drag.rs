//! Taking a panel to another place, with the pointer or with the keyboard, and the preview of where it will be.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_primitives::live_region;
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, PointerEvents, Side, WhiteSpace};
use nativeview_view::{AnyView, AriaProps, Node, Show, Text, View};

use crate::theme::{use_theme, with_alpha};

use super::DockCx;
use super::config::DockCenterDrop;
use super::layout::{DockLayoutGeometry, DockRect, DockViewport};
use super::node::{DockGroupId, DockZone};
use super::state::DockTreeState;

/// Where a dragged panel goes when it is let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockDropTarget {
    /// Into a group as a tab, or beside it.
    Zone {
        /// Group under the pointer, or chosen with the keyboard.
        group: DockGroupId,
        /// Zone of that group.
        zone: DockZone,
    },
    /// To the place of the panel in front of a group, which goes to the place that becomes free.
    Swap {
        /// That group.
        group: DockGroupId,
    },
    /// To a whole side of the dock. [`Side::Left`] is the leading one.
    Edge(Side),
}

/// The places of a group as they lie on the screen, whatever a drop does there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Side(Side),
    Middle,
    /// The place for a swap while the middle is for a tab.
    BelowMiddle,
}

impl Place {
    /// The next place of the group in the direction of `toward`, or `None` at its end.
    fn beyond(self, toward: Side, center: DockCenterDrop) -> Option<Self> {
        let has_below = center == DockCenterDrop::TabAndSwap;
        match self {
            Self::Side(edge) if edge == toward => None,
            Self::Side(edge) if edge == toward.opposite() => {
                Some(if toward == Side::Top && has_below { Self::BelowMiddle } else { Self::Middle })
            }
            Self::Middle if toward == Side::Bottom && has_below => Some(Self::BelowMiddle),
            Self::BelowMiddle if toward == Side::Top => Some(Self::Middle),
            _ => Some(Self::Side(toward)),
        }
    }
}

impl DockDropTarget {
    /// The group that it is about, if it is about one.
    #[must_use]
    pub const fn group(self) -> Option<DockGroupId> {
        match self {
            Self::Zone { group, .. } | Self::Swap { group } => Some(group),
            Self::Edge(_) => None,
        }
    }

    /// The same one as people see it where they read from right to left.
    fn mirrored(self) -> Self {
        let mirrored = |edge: Side| if edge.is_vertical() { edge } else { edge.opposite() };
        match self {
            Self::Zone { group, zone } => {
                Self::Zone { group, zone: zone.side().map_or(zone, |side| DockZone::Beside(mirrored(side))) }
            }
            Self::Swap { .. } => self,
            Self::Edge(edge) => Self::Edge(mirrored(edge)),
        }
    }

    /// What a drop at `place` of `group` is for.
    fn at(group: DockGroupId, place: Place, center: DockCenterDrop) -> Self {
        match (place, center) {
            (Place::Side(edge), _) => Self::Zone { group, zone: DockZone::Beside(edge) },
            (Place::Middle, DockCenterDrop::Tab | DockCenterDrop::TabAndSwap)
            | (Place::BelowMiddle, DockCenterDrop::Tab) => Self::Zone { group, zone: DockZone::Center },
            (Place::Middle, DockCenterDrop::Swap)
            | (Place::BelowMiddle, DockCenterDrop::Swap | DockCenterDrop::TabAndSwap) => Self::Swap { group },
        }
    }

    /// The way back from [`Self::at`].
    fn place(self, center: DockCenterDrop) -> Option<(DockGroupId, Place)> {
        match self {
            Self::Swap { group } if center == DockCenterDrop::TabAndSwap => Some((group, Place::BelowMiddle)),
            Self::Swap { group } => Some((group, Place::Middle)),
            Self::Zone { group, zone } => Some((group, zone.side().map_or(Place::Middle, Place::Side))),
            Self::Edge(_) => None,
        }
    }

    /// This target for `panel` as `center` allows it, or `None` when a drop does nothing.
    fn offered<K: Clone + Eq + 'static>(
        self,
        state: &DockTreeState<K>,
        panel: &K,
        center: DockCenterDrop,
    ) -> Option<Self> {
        let target = self.place(center).map_or(self, |(group, place)| {
            // A spine has one place.
            let place = if state.is_group_collapsed(group) { Place::Middle } else { place };
            Self::at(group, place, center)
        });
        target.after(state, panel).map(|_| target)
    }

    /// The layout after a drop of `panel`, tried on a copy. `None` when the drop does nothing.
    fn after<K: Clone + Eq + 'static>(self, state: &DockTreeState<K>, panel: &K) -> Option<DockTreeState<K>> {
        let (source, _) = state.find_panel(panel)?;
        let mut next = state.clone();
        let is_new = match self {
            Self::Zone { group, zone: DockZone::Center } | Self::Swap { group } if group == source => false,
            Self::Zone { group, zone } => next.move_panel(panel, group, zone),
            Self::Swap { group } => next.swap_panels(panel, state.active_panel(group)?),
            // Beside one group alone, the sides of that group are the same places.
            Self::Edge(edge) => next.move_panel_to_edge(panel, edge) && next.group_count() > 2,
        };
        is_new.then_some(next)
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

    /// The first target to offer for the keyboard: the middle of another group, or else a side of its own one or of the
    /// dock.
    pub(super) fn first<K: Clone + Eq + 'static>(
        state: &DockTreeState<K>,
        geometry: &DockLayoutGeometry,
        panel: &K,
        center: DockCenterDrop,
    ) -> Option<Self> {
        let (source, _) = state.find_panel(panel)?;
        let seen = geometry.groups.iter().filter(|g| g.visible).map(|g| g.group_id);
        let others = seen.filter(|&id| id != source).map(|id| Self::at(id, Place::Middle, center));
        let edges = [Side::Right, Side::Left, Side::Bottom, Side::Top];
        let own = edges.into_iter().map(|edge| Self::at(source, Place::Side(edge), center));
        others.chain(own).chain(edges.into_iter().map(Self::Edge)).find_map(|target| target.offered(state, panel, center))
    }

    /// The target after `key`: an arrow goes through the places of the group in its direction, from there on to the next
    /// group, and behind the last one to the edge of the dock. Tab goes through the groups. `None` for other keys, and
    /// where nothing follows.
    pub(super) fn step<K: Clone + Eq + 'static>(
        self,
        state: &DockTreeState<K>,
        geometry: &DockLayoutGeometry,
        panel: &K,
        key: &str,
        backward: bool,
        center: DockCenterDrop,
    ) -> Option<Self> {
        let count = geometry.groups.len();
        let try_at = |group, place| Self::at(group, place, center).offered(state, panel, center);
        if key == "Tab" {
            // From an edge of the dock it begins with the first group, or backward with the last one.
            let at = self.group().and_then(|id| geometry.groups.iter().position(|g| g.group_id == id));
            let at = at.unwrap_or(if backward { 0 } else { count.checked_sub(1)? });
            return (1..=count).find_map(|by| {
                let next = geometry.groups[(at + if backward { count - by } else { by }) % count];
                next.visible.then(|| try_at(next.group_id, Place::Middle))?
            });
        }
        let toward = match key {
            "ArrowLeft" => Side::Left,
            "ArrowRight" => Side::Right,
            "ArrowUp" => Side::Top,
            "ArrowDown" => Side::Bottom,
            _ => return None,
        };
        let (mut group, mut place) = match self {
            Self::Edge(edge) if edge == toward => return None,
            Self::Edge(edge) if edge == toward.opposite() => {
                let at = (geometry.group_at_edge(edge)?, Place::Side(edge));
                if let Some(next) = try_at(at.0, at.1) {
                    return Some(next);
                }
                at
            }
            Self::Edge(_) => return Self::Edge(toward).offered(state, panel, center),
            Self::Zone { .. } | Self::Swap { .. } => self.place(center)?,
        };
        // Places where a drop does nothing are passed over.
        for _ in 0..=count * 4 {
            match place.beyond(toward, center).filter(|_| !state.is_group_collapsed(group)) {
                Some(next) => place = next,
                None => match geometry.neighbour(group, toward) {
                    Some(next) => (group, place) = (next, Place::Side(toward.opposite())),
                    None => return Self::Edge(toward).offered(state, panel, center),
                },
            }
            if let Some(next) = try_at(group, place) {
                return Some(next);
            }
        }
        None
    }
}

/// What is under a pointer, also when the dragged panel cannot go there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Hit {
    edge: Option<Side>,
    target: Option<DockDropTarget>,
}

impl Hit {
    pub(super) fn at(geometry: &DockLayoutGeometry, (x, y): (f32, f32), center: DockCenterDrop) -> Self {
        let target = geometry.hit_test(x, y).map(|(group, zone)| {
            let is_below = || geometry.group(group).is_some_and(|group| group.center_rects()[1].contains(x, y));
            let place = match zone.side() {
                Some(edge) => Place::Side(edge),
                None if is_below() => Place::BelowMiddle,
                None => Place::Middle,
            };
            DockDropTarget::at(group, place, center)
        });
        Self { edge: geometry.edge_at(x, y), target }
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
    /// What is under the pointer.
    pub(super) hit: Option<Hit>,
}

impl<K: Clone + Eq + 'static> DockDragSession<K> {
    pub(super) const fn new(panel_id: K, target: Option<DockDropTarget>, is_keyboard: bool) -> Self {
        Self { panel_id, target, is_keyboard, hit: None }
    }

    /// The pointer is over `hit` now. Where the edge of the dock is no place for the panel, the group there may be one.
    pub(super) fn aim(&mut self, state: &DockTreeState<K>, hit: Hit, center: DockCenterDrop) {
        self.hit = Some(hit);
        let offered = |target: DockDropTarget| target.offered(state, &self.panel_id, center);
        self.target = hit.edge.and_then(|edge| offered(DockDropTarget::Edge(edge))).or_else(|| offered(hit.target?));
    }

    /// The same panel on its way in another layout: the keyboard keeps its target as long as there is one, the pointer
    /// means what is under it at `pointer` now. `None` when the panel is gone, or the keyboard has no place for it.
    pub(super) fn carried_over(
        mut self,
        state: &DockTreeState<K>,
        geometry: &DockLayoutGeometry,
        pointer: (f32, f32),
        center: DockCenterDrop,
    ) -> Option<Self> {
        state.find_panel(&self.panel_id)?;
        if self.is_keyboard {
            let kept = self.target.and_then(|target| target.offered(state, &self.panel_id, center));
            self.target = Some(kept.or_else(|| DockDropTarget::first(state, geometry, &self.panel_id, center))?);
        } else {
            self.aim(state, Hit::at(geometry, pointer, center), center);
        }
        Some(self)
    }
}

/// The place that a dragged panel gets, the two choices in the middle of a panel, and what screen readers say about it.
pub(super) fn drop_preview<K: Clone + Eq + 'static>(cx: DockCx<K>) -> (impl View, impl View, impl View) {
    let target = move || cx.dock.drag.with(|drag| drag.as_ref().and_then(|drag| drag.target));
    let rect = Memo::new(move || cx.dock.drop_rect());
    let label = move |target: DockDropTarget| {
        let on_screen = if cx.rtl.get() { target.mirrored() } else { target };
        cx.labels.with(|labels| labels.drop_label(on_screen).to_owned())
    };
    // The places of the two choices, while the target is one of them.
    let choices = Memo::new(move || {
        if cx.center_drop.get() != DockCenterDrop::TabAndSwap {
            return None;
        }
        let group = match target()? {
            DockDropTarget::Zone { group, zone: DockZone::Center } | DockDropTarget::Swap { group } => group,
            DockDropTarget::Zone { .. } | DockDropTarget::Edge(_) => return None,
        };
        let layout = cx.dock.geometry.with(|geometry| geometry.group(group).copied())?;
        layout.spine.is_none().then(|| (group, layout.center_rects()))
    });
    let says = move || -> Cow<'static, str> {
        let Some(target) = target() else {
            return Cow::Borrowed("");
        };
        let title = cx.dock.with_panels(|state| {
            let group = state.group(target.group()?)?;
            group.panels.get(group.active).map(|panel| panel.title.clone())
        });
        let label = label(target);
        Cow::Owned(title.map_or_else(|| label.clone(), |title| format!("{label}: {title}")))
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
                .child(Show::new(
                    move || choices.with(Option::is_none),
                    move || chip(move || target().map(label).unwrap_or_default(), || true),
                ))
        },
    );
    let choice = move |place: Place, at: usize, name: &'static str| {
        let here = move || {
            choices.with(|choices| {
                choices.map(|(group, _)| DockDropTarget::at(group, place, DockCenterDrop::TabAndSwap))
            })
        };
        let id = cx.id(format_args!("{name}"));
        Node::new()
            .debug_id(id.clone())
            .test_id(id)
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                cx.place(choices.with(|choices| choices.map_or(DockRect::ZERO, |(_, rects)| rects[at])))
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .pointer_events(PointerEvents::None)
                    .z_index(2)
            })
            .child(chip(move || here().map(label).unwrap_or_default(), move || here() == target()))
    };
    let choices = Show::new(
        move || choices.with(Option::is_some),
        move || {
            AnyView::new((
                choice(Place::Middle, 0, "drop-middle"),
                choice(Place::BelowMiddle, 1, "drop-below-middle"),
            ))
        },
    );
    (preview, choices, live_region(AriaLive::Polite, says))
}

/// The name of a place. The one that the panel goes to has the color of the preview.
fn chip(text: impl Fn() -> String + 'static, is_chosen: impl Fn() -> bool + 'static) -> impl View {
    Node::new()
        .style(move || {
            let theme = use_theme();
            let (border, color) = if is_chosen() {
                (theme.border.focus, theme.text.primary)
            } else {
                (theme.border.default, theme.text.secondary)
            };
            TypedStyle::new()
                .max_width_pct(100.0)
                .padding_xy(theme.spacing.sm, 2.0)
                .border_width(1.0)
                .border_color(border)
                .border_radius(theme.radius.sm)
                .background(theme.surface.raised)
                .color(color)
                .font_size(theme.typography.label.size)
                .font_weight(600)
                .white_space(WhiteSpace::NoWrap)
        })
        .child(Text(text))
}
