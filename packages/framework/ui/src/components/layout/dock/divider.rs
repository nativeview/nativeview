//! The bar between the two sides of a split of [`super::DockLayout`].

use nativeview_primitives::{
    SplitHost, SplitMetrics, SplitPlace, SplitSide, cancel_split_drag, split_divider, split_divider_style,
};
use nativeview_reactive::{Memo, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{Display, PointerEvents};
use nativeview_view::{AriaProps, Node, View};

use crate::components::interactive::hover_bg;
use crate::focus::Orientation;
use crate::theme::use_theme;

use super::node::{DockAction, DockSplitId};
use super::{DockCx, with_inner_ring};

/// The split `id` as its divider sees it.
struct Split<K: Clone + Eq + 'static> {
    cx: DockCx<K>,
    id: DockSplitId,
}

impl<K: Clone + Eq + 'static> Copy for Split<K> {}

impl<K: Clone + Eq + 'static> Clone for Split<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: Clone + Eq + 'static> SplitHost for Split<K> {
    fn metrics(self) -> Option<SplitMetrics> {
        let layout = self.cx.dock.geometry.with(|geometry| geometry.split(self.id).copied())?;
        self.cx.dock.with_state(|state| {
            let split = state.split_at(self.id).filter(|_| layout.visible && layout.resizable)?;
            Some(layout.metrics(split))
        })
    }

    fn put(self, place: SplitPlace) {
        let Self { cx, id } = self;
        if cx.dock.set_split_ratio(id, place.ratio)
            && let Some(ratio) = cx.dock.split_ratio(id)
        {
            cx.emit(DockAction::Resized { split: id, ratio });
        }
        for (side, collapsed) in SplitSide::BOTH.into_iter().zip(place.folded) {
            if cx.dock.with_state(|state| state.is_side_collapsed(id, side)) == collapsed {
                continue;
            }
            let mut changed = Vec::new();
            cx.dock.set_side_collapsed(id, side, collapsed, |group| changed.push(group));
            for group in changed {
                cx.emit(DockAction::Collapsed { group, collapsed });
            }
        }
    }

    fn axis(self) -> Orientation {
        let axis = self.cx.dock.with_state(|state| state.split_at(self.id).map(|split| split.orientation));
        axis.unwrap_or(Orientation::Horizontal)
    }

    fn is_rtl(self) -> bool {
        self.cx.rtl.get()
    }

    fn held(self) -> Option<SplitMetrics> {
        self.cx.dock.divider.get().filter(|(id, _)| *id == self.id).map(|(_, held)| held)
    }

    fn hold(self, held: Option<SplitMetrics>) {
        // One divider at a time: a second finger on another one takes nothing from the first.
        if self.cx.dock.divider.get().is_none_or(|(id, _)| id == self.id) {
            self.cx.dock.divider.set(held.map(|held| (self.id, held)));
        }
    }

    fn takes_keys(self) -> bool {
        !self.cx.is_arranging()
    }

    fn value_text(self, percent: f32) -> String {
        let folded = self.cx.dock.with_panels(|state| state.folded_titles(self.id));
        let text = folded.map(|titles| self.cx.labels.with(|labels| labels.collapsed_value(&titles)));
        text.unwrap_or_else(|| format!("{percent}%"))
    }
}

impl<K: Clone + Eq + 'static> DockCx<K> {
    /// Puts a held divider back. Returns `false` if there is none.
    pub(super) fn cancel_divider(self) -> bool {
        self.dock.divider.get().is_some_and(|(id, _)| cancel_split_drag(Split { cx: self, id }))
    }
}

/// The divider of the split `at`. One of another axis is another divider.
pub(super) fn divider<K: Clone + Eq + 'static>(
    cx: DockCx<K>,
    at: ReadSignal<(DockSplitId, Orientation)>,
) -> impl View {
    let (split_id, orientation) = at.peek();
    let id = cx.id(format_args!("divider-{}", split_id.0));
    let layout = Memo::new(move || cx.dock.geometry.with(|geometry| geometry.split(split_id).copied()));

    let aria = AriaProps::new()
        .label(move || cx.labels.with(|labels| labels.resize_label(orientation).to_owned()))
        .controls(move || {
            cx.dock.structure_rev_signal().get();
            let first = cx.dock.with_state(|s| s.split_at(split_id).map(|split| split.first.first_group().id));
            first.map(|group| cx.id(format_args!("group-{}", group.0)))
        });

    Node::new()
        .debug_id(id.clone())
        .test_id(id)
        .data_slot("dock-divider")
        .aria(aria)
        .with(split_divider(Split { cx, id: split_id }, cx.divider))
        .style(move || {
            let Some(layout) = layout.get().filter(|layout| {
                layout.visible && layout.divider_rect.width > 0.0 && layout.divider_rect.height > 0.0
            }) else {
                return TypedStyle::new().display(Display::None);
            };
            let theme = use_theme();
            let style = cx.place(layout.divider_rect).background(theme.border.default);
            if !layout.resizable {
                return style.pointer_events(PointerEvents::None);
            }
            let (hover, held) = (hover_bg(&theme, theme.border.strong), theme.border.focus);
            with_inner_ring(split_divider_style(style, orientation), &theme)
                .on_hover_with(|p| p.bg(hover))
                .on_active_with(|p| p.bg(held))
                .on_focus_visible_with(|p| p.bg(held))
        })
}
