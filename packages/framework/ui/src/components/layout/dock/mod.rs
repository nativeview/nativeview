//! Accessible recursive docking layout ([`DockLayout`]) and reactive controller ([`DockHandle`],
//! [`use_dock_state`]): nested splits with resizable dividers, groups of tabs that fold to a spine or fill the whole
//! dock, panels that people take to another place, and binary persistence without serde.
//!
//! A panel is mounted once and stays where it is in the tree of nodes: a flat layer of panels lies over the headers, and
//! [`DockLayoutGeometry`] says where each one is. So nothing that people do to the layout costs a panel its scroll
//! position, its caret, or its state.

mod codec;
pub mod config;
pub mod divider;
pub mod drag;
pub mod group;
pub mod handle;
pub mod layout;
pub mod node;
mod ops;
pub mod state;

pub use config::{DockCenterDrop, DockHeaderMode, DockLabels, DockSizeConstraints};
pub use drag::{DockDragSession, DockDropTarget};
pub use handle::{DockHandle, use_dock_state};
pub use layout::{
    DockGroupLayout, DockLayoutGeometry, DockRect, DockSplitLayout, DockViewport,
};
pub use node::{
    DockAction, DockGroup, DockGroupId, DockNode, DockPanel, DockSplit, DockSplitId, DockZone,
    MAX_DOCK_DEPTH, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, hit_test_drop_zone,
};
pub use state::DockTreeState;

use std::fmt;
use std::hash::Hash;

use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_primitives::{DEFAULT_SNAP_TOLERANCE_PX, ResizeSteps, SplitDividerOptions};
use nativeview_reactive::{
    Callback, CopyProp, Memo, ReadSignal, StoredValue, create_effect, on_cleanup, untrack,
};
use nativeview_style::TypedStyle;
use nativeview_tables::{LayoutDirection, StylePatchExt};
use nativeview_tables::tables::{AriaRole, CursorKind, Display, Overflow, Visibility};
use nativeview_view::{
    AnyView, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
    on_reconcile_end, use_node_rect, use_node_ref,
};

use crate::components::interactive::{InteractionProps, use_instance_id};
use nativeview_primitives::pan::{PanEvent, PanNodeExt, PanPhase};
use crate::components::sliding_panes::DEFAULT_SPINE_WIDTH_PX;
use crate::focus::Orientation;
use crate::parts::use_reading_direction;
use crate::theme::{Theme, use_theme};

use config::dock_header_height_px;
use group::GroupRow;

/// Callback rendering the body view of a docked panel identified by `K`.
pub type DockPanelRenderer<K> = Callback<K, AnyView>;

/// What the pointer that is down on a tab does.
#[derive(Clone, PartialEq)]
enum Grab<K> {
    None,
    /// It may still be a click, or a finger that scrolls the tabs.
    Held { panel: K, is_touch: bool },
    /// It took the panel along. Stays until the next pointer goes down.
    Dragged,
}

/// Everything that the parts of one [`DockLayout`] share.
struct DockCx<K: Clone + Eq + 'static> {
    dock: DockHandle<K>,
    base_id: StoredValue<String>,
    rtl: Memo<bool>,
    header_mode: CopyProp<DockHeaderMode>,
    center_drop: CopyProp<DockCenterDrop>,
    labels: CopyProp<DockLabels>,
    divider: SplitDividerOptions,
    on_action: Option<Callback<DockAction<K>>>,
    /// The panel of the tab under a pointer that goes down, until the dock has heard of it. Only the first pointer gets
    /// to `grab`: another one meanwhile changes nothing.
    pressed: StoredValue<Option<K>>,
    grab: StoredValue<Grab<K>>,
}

impl<K: Clone + Eq + 'static> Copy for DockCx<K> {}

impl<K: Clone + Eq + 'static> Clone for DockCx<K> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: Clone + Eq + 'static> DockCx<K> {
    fn emit(self, action: DockAction<K>) {
        if let Some(cb) = self.on_action {
            let _ = cb.try_call(action);
        }
    }

    fn id(self, part: fmt::Arguments<'_>) -> String {
        self.base_id.with(|base| format!("{base}-{part}"))
    }

    /// Puts a node at `rect`, as it is on the screen.
    fn place(self, rect: DockRect) -> TypedStyle {
        let rect = if self.rtl.get() {
            rect.mirrored(self.dock.geometry.with(|geometry| geometry.viewport.width))
        } else {
            rect
        };
        TypedStyle::new()
            .position_absolute()
            .inset_left_px(rect.x)
            .inset_top_px(rect.y)
            .width_px(rect.width)
            .height_px(rect.height)
    }

    /// `key` as it is where people read from left to right.
    fn logical_key(self, key: &str) -> &str {
        match key {
            "ArrowLeft" if untrack(|| self.rtl.get()) => "ArrowRight",
            "ArrowRight" if untrack(|| self.rtl.get()) => "ArrowLeft",
            key => key,
        }
    }

    /// Whether a panel is on its way to another place.
    fn is_arranging(self) -> bool {
        self.dock.drag.with_untracked(Option::is_some)
    }

    fn commit(self) {
        let target = self.dock.drag.with_untracked(|drag| drag.as_ref()?.target?.group());
        let folded = target.filter(|&group| self.dock.is_group_collapsed(group));
        if let Some(action) = self.dock.commit_arrange() {
            self.emit(action);
            if let Some(group) = folded.filter(|&group| !self.dock.is_group_collapsed(group)) {
                self.emit(DockAction::Collapsed { group, collapsed: false });
            }
        }
    }

    /// The keys while something is dragged. Returns `false` for the others.
    fn arrange_key(self, key: &str, shift: bool, repeat: bool) -> bool {
        if key == "Escape" {
            return self.cancel_divider() || self.dock.cancel_arrange();
        }
        if !self.dock.drag.with_untracked(|drag| drag.as_ref().is_some_and(|drag| drag.is_keyboard)) {
            return false;
        }
        match key {
            "Enter" | " " | "Space" if repeat => {}
            "Enter" | " " | "Space" => self.commit(),
            "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "Tab" => {
                self.dock.step_keyboard_arrange(self.logical_key(key), shift);
            }
            _ => return false,
        }
        true
    }

    /// Follows the pointer that went down on a tab. `origin` is where the dock is.
    fn drag_tab(self, pan: PanEvent, origin: (f32, f32)) {
        let follow = || {
            let viewport = self.dock.geometry.with_untracked(|geometry| geometry.viewport);
            let x = pan.norm_x.map_or(pan.x - origin.0, |x| x * viewport.width);
            let y = pan.norm_y.map_or(pan.y - origin.1, |y| y * viewport.height);
            self.dock.drag_to((if untrack(|| self.rtl.get()) { viewport.width - x } else { x }, y));
        };
        match pan.phase {
            PanPhase::Start => {}
            PanPhase::Move => {
                let held = self.grab.with(|grab| match grab {
                    // A finger that goes sideways scrolls the tabs. Out of the row, it takes the tab along.
                    Grab::Held { is_touch: true, .. } if pan.total_dx.abs() >= pan.total_dy.abs() => None,
                    Grab::Held { panel, .. } => Some(panel.clone()),
                    Grab::None | Grab::Dragged => None,
                });
                if let Some(panel) = held {
                    self.grab.set(Grab::Dragged);
                    self.dock.start_drag(panel);
                }
                follow();
            }
            PanPhase::End => {
                follow();
                if self.dock.drag.with_untracked(|drag| drag.as_ref().is_some_and(|drag| !drag.is_keyboard)) {
                    self.commit();
                }
            }
            PanPhase::Cancel => {
                self.dock.cancel_arrange();
            }
        }
    }
}

/// IDE-style docking workspace: nested splits with resizable dividers, and groups of tabs.
///
/// People drag a tab to the sides of a group to split it, or to its middle or its header to add the panel to it. The
/// lower part of the middle swaps the panel with the one that is there. `center_drop` leaves one of these two: with
/// [`DockCenterDrop::Swap`], nothing that people do gives a group another tab. At the edge of the whole dock, the panel
/// gets that side. An overlay shows the place that the panel gets. With the keyboard, `Space` on a tab lifts its panel, arrows and `Tab`
/// choose the place, `Enter` lets it go, and `Escape` leaves it where it was. `Shift` with an arrow moves a tab within
/// its row.
///
/// A divider snaps to `snap_detents` (25%, 50% and 75% by default, none with an empty list) within `snap_tolerance_px`
/// when it is let go, unless Alt or Option is held. A double click brings back the ratio that the split began with.
/// Dragged below the [`collapse_threshold_px`](DockSizeConstraints::collapse_threshold_px) of a group, it folds the group
/// to a spine.
///
/// The focused divider moves by `keyboard_steps`: 16 logical pixels for an arrow key, 64 with `Shift`. `Home` and `End`
/// go to the limits, `Enter` or `Space` folds the smaller side and opens it again, and `Delete` does what a double click
/// does.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DockLayout<K: Clone + Eq + Hash + 'static>(
    dock: DockHandle<K>,
    #[prop(into)] render_panel: DockPanelRenderer<K>,
    #[prop(default = DockHeaderMode::Tabs)] header_mode: Prop<DockHeaderMode>,
    #[prop(default = DockCenterDrop::TabAndSwap)] center_drop: Prop<DockCenterDrop>,
    #[prop(default)] labels: Prop<DockLabels>,
    #[prop(default = 6.0f32)] divider_size: Prop<f32>,
    #[prop(default = DEFAULT_SPINE_WIDTH_PX)] spine_size: Prop<f32>,
    #[prop(default = ResizeSteps::default())] keyboard_steps: Prop<ResizeSteps>,
    #[prop(default)] snap_detents: OptProp<Vec<f32>>,
    #[prop(default = DEFAULT_SNAP_TOLERANCE_PX)] snap_tolerance_px: Prop<f32>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(optional, strip_option, into)] on_action: Option<Callback<DockAction<K>>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let header_mode = header_mode.into_copy();
    let center_drop = center_drop.into_copy();
    let divider_size = divider_size.into_copy();
    let spine_size = spine_size.into_copy();
    let direction = direction.into_copy();
    let nv_style = nv_style.into_copy();
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-dock", tid_str.as_deref());

    let cx = DockCx {
        dock,
        base_id: StoredValue::new(base_id.clone()),
        rtl: Memo::new(move || use_reading_direction(direction.get()).is_rtl()),
        header_mode,
        center_drop,
        labels: labels.into_copy(),
        divider: SplitDividerOptions::new(keyboard_steps.into_copy(), snap_detents, snap_tolerance_px.into_copy()),
        on_action,
        pressed: StoredValue::new(None),
        grab: StoredValue::new(Grab::None),
    };

    let root = use_node_ref();
    let rect = use_node_rect(root);
    let viewport = Memo::new(move || {
        // Until the dock is laid out, the space that the app has is the best guess.
        let (width, height) = rect.get().map_or_else(
            || {
                let space = use_trait::<ContainerSize>();
                (space.width, space.height)
            },
            |rect| (rect.width, rect.height),
        );
        DockViewport {
            width,
            height,
            divider: divider_size.get(),
            header: dock_header_height_px(header_mode.get(), &use_theme()),
            spine: spine_size.get(),
        }
    });
    dock.set_viewport(untrack(|| viewport.get()));
    create_effect(move || dock.set_viewport(viewport.get()));
    create_effect(move || dock.set_center_drop(center_drop.get()));
    on_cleanup(move || {
        dock.let_go();
        dock.forget_focus_request();
    });

    let groups = Memo::new(move || {
        dock.structure_rev_signal().get();
        dock.with_state(|state| {
            let mut rows = Vec::new();
            if let Some(root) = state.root() {
                root.each_group(&mut |group| {
                    rows.push(GroupRow { id: group.id, panels: group.panels.clone() });
                });
            }
            rows
        })
    });
    let splits = Memo::new(move || {
        dock.structure_rev_signal().get();
        dock.with_state(|state| {
            let mut rows = Vec::new();
            if let Some(root) = state.root() {
                root.each_split(&mut |split| rows.push((split.id, split.orientation)));
            }
            rows
        })
    });
    // In the order in which they came: a node that moves among its siblings loses its place on the web.
    let mounted = StoredValue::new(Vec::<K>::new());
    let panels = Memo::new(move || {
        groups.with(|groups| {
            let docked = || groups.iter().flat_map(|group| group.panels.iter().map(|panel| &panel.id));
            mounted.with_mut(|mounted| {
                mounted.retain(|panel| docked().any(|docked| docked == panel));
                for panel in docked() {
                    if !mounted.contains(panel) {
                        mounted.push(panel.clone());
                    }
                }
                mounted.clone()
            })
        })
    });

    let (preview, choices, announcement) = drag::drop_preview(cx);
    Node::new()
        .node_ref(root)
        .debug_id(base_id.clone())
        .test_id(base_id)
        .data_slot("dock")
        .with(with)
        // Everything that could take the focus knows of the request then. What mounts later must not take it.
        .with(on_reconcile_end(move |_, _| dock.forget_focus_request()))
        .style(move || {
            let style = TypedStyle::new()
                .position_relative()
                .direction(use_reading_direction(direction.get()))
                .width_pct(100.0)
                .height_pct(100.0)
                .overflow_mode(Overflow::Hidden)
                .background(use_theme().surface.base);
            let is_dragged = dock.drag.with(|drag| drag.as_ref().is_some_and(|drag| !drag.is_keyboard));
            let style = if is_dragged { style.cursor(CursorKind::Grabbing) } else { style };
            style.merge_opt(nv_style.get().as_ref())
        })
        .on_key(InteractionEvent::KeyDown, move |ev_cx| {
            let ev = ev_cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            if cx.arrange_key(ev.key(), ev.shift(), ev.repeat()) {
                ev_cx.prevent_default();
                ev_cx.stop_propagation();
            }
        })
        .on_pan_in_scroller(
            // The tab that is under the pointer has said so before the event gets here.
            move |is_touch| {
                let panel = cx.pressed.with(Clone::clone);
                if let Some(panel) = panel.clone() {
                    cx.grab.set(Grab::Held { panel, is_touch });
                }
                panel.is_some()
            },
            move |pan| {
                let origin = untrack(|| rect.get()).map_or((0.0, 0.0), |rect| (rect.x, rect.y));
                cx.drag_tab(pan, origin);
            },
        )
        // After the pan has asked: the next pointer may go down elsewhere.
        .on_pointer(InteractionEvent::PointerDown, move |_| cx.pressed.set(None))
        .child(For::new(
            groups,
            |row: &GroupRow<K>| row.id,
            move |row: ReadSignal<GroupRow<K>>| group::group(cx, row),
        ))
        .child(For::new(
            splits,
            |&(id, axis): &(DockSplitId, Orientation)| (id, axis == Orientation::Horizontal),
            move |at: ReadSignal<(DockSplitId, Orientation)>| divider::divider(cx, at),
        ))
        .child(For::new(panels, K::clone, move |panel: ReadSignal<K>| {
            self::panel(cx, panel.peek(), render_panel)
        }))
        .child(preview)
        .child(choices)
        .child(announcement)
}

/// Shows the focus within the edges: what is next to a part of the dock would cover a ring around it.
fn with_inner_ring(style: TypedStyle, theme: &Theme) -> TypedStyle {
    let focus = theme.border.focus;
    style.on_focus_visible_with(move |p| p.outline(2.0, focus).outline_offset(-2.0))
}

/// The content of one panel, over the place that its group has for it.
fn panel<K: Clone + Eq + 'static>(
    cx: DockCx<K>,
    panel: K,
    render: DockPanelRenderer<K>,
) -> impl View {
    let (of, me) = (panel.clone(), panel.clone());
    let at = Memo::new(move || {
        cx.dock.structure_rev_signal().get();
        cx.dock.find_panel(&of)
    });
    let place = Memo::new(move || {
        cx.dock.tab_rev_signal().get();
        let (group, index) = at.get()?;
        let layout = cx.dock.geometry.with(|geometry| geometry.group(group).copied())?;
        let is_seen = layout.visible
            && layout.spine.is_none()
            && layout.body_rect.width > 0.0
            && layout.body_rect.height > 0.0;
        (is_seen && cx.dock.active_tab_index(group) == index).then_some(layout.body_rect)
    });
    let last = StoredValue::new(None);
    let part = move |name: &str| {
        at.get().map(|(group, index)| cx.id(format_args!("{name}-{}-{index}", group.0)))
    };
    let title = move || {
        let (group, index) = at.get()?;
        cx.dock.with_state(|state| Some(state.group(group)?.panels.get(index)?.title.clone()))
    };
    let has_tabs = move || cx.header_mode.get() == DockHeaderMode::Tabs;
    Node::new()
        .debug_id(move || part("panel"))
        .test_id(move || part("panel"))
        .data_slot("dock-panel")
        .aria(
            AriaProps::new()
                .role(move || Some(if has_tabs() { AriaRole::TabPanel } else { AriaRole::Region }))
                .labelled_by(move || part("tab").filter(|_| has_tabs()))
                .label(move || title().filter(|_| !has_tabs())),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16).focus_times(cx.dock.focus_times(move |wish| {
            // Without a header, nothing else stands for the panel.
            cx.header_mode.get() == DockHeaderMode::Hidden
                && *wish == me
                && cx.dock.find_panel(wish).is_some_and(|(group, _)| !cx.dock.is_group_collapsed(group))
        })))
        .style(move || {
            // Hidden, not unmounted: the panel keeps what people did in it. And hidden where it was, not taken out of
            // the layout: a browser moves the scroll position when lines break anew, and only moves it back in a box
            // that is laid out.
            let is_seen = place.with(Option::is_some);
            if is_seen {
                last.set(place.get());
            }
            let Some(rect) = last.get() else {
                return TypedStyle::new().display(Display::None);
            };
            let theme = use_theme();
            let style = cx.place(rect).flex_col().overflow_mode(Overflow::Hidden);
            let style = if is_seen { style } else { style.visibility(Visibility::Hidden) };
            with_inner_ring(style.background(theme.surface.base), &theme)
        })
        .child(render.render(panel))
}
