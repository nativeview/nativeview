//! What is above the panel of a group of [`super::DockLayout`]: its tabs or title and its controls, or its spine.

use std::hash::Hash;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent, NV_POINTER_TYPE_TOUCH};
use nativeview_reactive::{Memo, ReadSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::TouchAction;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, AriaTriState, CursorKind, Display, Overflow, ScrollAxes, Scrollbars,
    TextOverflow, UserSelect, WhiteSpace,
};
use nativeview_view::{
    AnyView, AriaProps, For, IntoOptTextProp, Match, Node, ScrollProps, Show, Text, View,
};

use crate::components::interactive::{InteractionProps, with_pressable_states};
use crate::components::sliding_panes::spine::{spine_surface, spine_title};
use crate::focus::Orientation;
use crate::theme::{Theme, use_theme};

use super::config::DockHeaderMode;
use super::handle::DockFocus;
use super::node::{DockAction, DockGroupId, DockPanel};
use super::{DockCx, Grab, with_inner_ring};

/// A group and its tabs.
#[derive(Clone, PartialEq)]
pub(super) struct GroupRow<K> {
    pub id: DockGroupId,
    pub panels: Vec<DockPanel<K>>,
}

#[derive(Clone, PartialEq)]
struct Tab<K> {
    panel: DockPanel<K>,
    at: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Chrome {
    Header(DockHeaderMode),
    Spine(Orientation),
}

/// The titles of all panels, as they are on a spine.
fn titles<K>(panels: &[DockPanel<K>]) -> String {
    let mut all = String::new();
    for panel in panels {
        if !all.is_empty() {
            all.push_str(" · ");
        }
        all.push_str(&panel.title);
    }
    all
}

impl<K: Clone + Eq + 'static> DockCx<K> {
    fn activate(self, panel: &K) {
        if self.dock.activate_panel(panel)
            && let Some((group, _)) = self.dock.find_panel(panel)
        {
            self.emit(DockAction::Activated { group, panel: panel.clone() });
        }
    }

    fn close(self, panel: &K) {
        let group = self.dock.find_panel(panel).map(|(group, _)| group);
        if !self.dock.close_panel(panel) {
            return;
        }
        let next = self.dock.with_state(|state| {
            let left = group.and_then(|group| state.group(group));
            let left = left.or_else(|| state.root().map(|root| root.first_group()))?;
            left.panels.get(left.active).map(|panel| panel.id.clone())
        });
        if let Some(next) = next {
            self.dock.request_focus(DockFocus::Panel(next));
        }
        self.emit(DockAction::Closed { panel: panel.clone() });
    }

    fn collapse(self, group: DockGroupId) {
        if self.dock.collapse_group(group) {
            self.dock.request_focus(DockFocus::Spine(group));
            self.emit(DockAction::Collapsed { group, collapsed: true });
        }
    }

    fn expand(self, group: DockGroupId) {
        if self.dock.uncollapse_group(group) {
            if let Some(panel) = self.dock.active_panel(group) {
                self.dock.request_focus(DockFocus::Panel(panel));
            }
            self.emit(DockAction::Collapsed { group, collapsed: false });
        }
    }

    /// Goes to another tab of the group of `panel` for `key`, or moves the tab itself with `shift`. Returns `false` for
    /// other keys.
    fn tab_key(self, panel: &K, key: &str, shift: bool) -> bool {
        let Some((group, at)) = self.dock.find_panel(panel) else {
            return false;
        };
        let count = self.dock.with_state(|state| state.group(group).map_or(0, |group| group.panels.len()));
        let next = match self.logical_key(key) {
            "ArrowRight" => (at + 1) % count,
            "ArrowLeft" => (at + count - 1) % count,
            "Home" => 0,
            "End" => count - 1,
            _ => return false,
        };
        if shift {
            // A tab at the end of the row stays there.
            if at.abs_diff(next) == 1 && self.dock.reorder_tab(group, at, next) {
                self.dock.request_focus(DockFocus::Panel(panel.clone()));
                self.emit(DockAction::Reordered { group, from: at, to: next });
            }
            return true;
        }
        let next = self.dock.with_state(|state| state.group(group)?.panels.get(next).map(|p| p.id.clone()));
        if let Some(next) = next.filter(|next| next != panel) {
            self.activate(&next);
            self.dock.request_focus(DockFocus::Panel(next));
        }
        true
    }

    /// Lets people take `panel` to another place with `node`: with the pointer, or with Space and the keys of
    /// [`DockCx::arrange_key`].
    fn grip(self, node: Node, panel: impl Fn() -> Option<K> + Copy + 'static) -> Node {
        node.with(InteractionProps::new().focusable(true).focus_times(move || {
            panel().map_or(0, |panel| self.dock.focus_times(&DockFocus::Panel(panel)))
        }))
        .on_focus(move |_| self.dock.focus_arrived())
        .on_blur(move |_| {
            if self.dock.drag.with_untracked(|drag| drag.as_ref().is_some_and(|drag| drag.is_keyboard)) {
                self.dock.cancel_arrange();
            }
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            let ev = cx.event();
            let panel = untrack(panel).filter(|_| ev.pointer_button() == 0);
            let is_touch = ev.pointer_type() == NV_POINTER_TYPE_TOUCH;
            self.grab.set(panel.map_or(Grab::None, |panel| Grab::Held { panel, is_touch, is_new: true }));
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            let is_plain = !(ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() || ev.shift());
            if !is_plain || self.is_arranging() || !matches!(ev.key(), " " | "Space") {
                return;
            }
            let is_first = !ev.repeat();
            cx.prevent_default();
            cx.stop_propagation();
            if is_first && let Some(panel) = untrack(panel) {
                self.dock.start_keyboard_arrange(&panel);
            }
        })
    }
}

/// The header or the spine of the group in `row`.
pub(super) fn group<K: Clone + Eq + Hash + 'static>(
    cx: DockCx<K>,
    row: ReadSignal<GroupRow<K>>,
) -> impl View {
    let group = row.with(|row| row.id);
    let id = cx.id(format_args!("group-{}", group.0));
    let layout = Memo::new(move || cx.dock.geometry.with(|geometry| geometry.group(group).copied()));
    let chrome = Memo::new(move || match layout.get()?.spine {
        Some(axis) => Some(Chrome::Spine(axis)),
        None => Some(Chrome::Header(cx.header_mode.get())).filter(|c| *c != Chrome::Header(DockHeaderMode::Hidden)),
    });
    Node::new()
        .debug_id(id.clone())
        .test_id(id)
        .data_slot("dock-group")
        .style(move || {
            let place = layout.get().filter(|layout| layout.visible && chrome.get().is_some());
            place.map_or_else(
                || TypedStyle::new().display(Display::None),
                |layout| {
                    let rect = if layout.spine.is_some() { layout.rect } else { layout.header_rect() };
                    cx.place(rect).flex_col().overflow_mode(Overflow::Hidden)
                },
            )
        })
        .child(Match::new(chrome, move |chrome| match *chrome {
            None => AnyView::empty(),
            Some(Chrome::Spine(axis)) => AnyView::new(spine(cx, row, group, axis)),
            Some(Chrome::Header(mode)) => AnyView::new(header(cx, row, group, mode)),
        }))
}

fn spine<K: Clone + Eq + 'static>(
    cx: DockCx<K>,
    row: ReadSignal<GroupRow<K>>,
    group: DockGroupId,
    axis: Orientation,
) -> impl View {
    let id = cx.id(format_args!("spine-{}", group.0));
    let titles = move || row.with(|row| titles(&row.panels));
    Node::new()
        .debug_id(id.clone())
        .test_id(id)
        .data_slot("dock-spine")
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(move || cx.labels.with(|labels| labels.expand_label(&titles()))),
        )
        .with(
            InteractionProps::new()
                .focusable(true)
                .tab_index(0i16)
                .focus_times(move || cx.dock.focus_times(&DockFocus::Spine(group))),
        )
        .style(|| {
            spine_surface(&use_theme())
                .flex_col()
                .justify_content(FlexJustify::Center)
                .width_pct(100.0)
                .height_pct(100.0)
        })
        .on_focus(move |_| cx.dock.focus_arrived())
        .on_press(move |_| cx.expand(group))
        .on_key(InteractionEvent::KeyDown, move |ev_cx| {
            let ev = ev_cx.event();
            let is_plain = !(ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() || cx.is_arranging());
            if is_plain && matches!(ev.key(), "Enter" | " ") {
                ev_cx.prevent_default();
                ev_cx.stop_propagation();
                cx.expand(group);
            }
        })
        .child(spine_title(move || titles().into(), move || match axis {
            Orientation::Horizontal if cx.rtl.get() => 90.0,
            Orientation::Horizontal => -90.0,
            Orientation::Vertical => 0.0,
        }))
}

fn header<K: Clone + Eq + Hash + 'static>(
    cx: DockCx<K>,
    row: ReadSignal<GroupRow<K>>,
    group: DockGroupId,
    mode: DockHeaderMode,
) -> impl View {
    let has_others = move || cx.dock.geometry.with(|geometry| geometry.groups.len() > 1);
    let is_maximized = Memo::new(move || {
        cx.dock.maximize_rev_signal().get();
        cx.dock.maximized_group() == Some(group)
    });
    let lead = if mode == DockHeaderMode::Tabs {
        AnyView::new(tabs(cx, row, group))
    } else {
        AnyView::new(title(cx, row, group))
    };
    let collapse = Show::new(
        move || has_others() && !is_maximized.get(),
        move || {
            control(
                cx.id(format_args!("collapse-{}", group.0)),
                move || cx.labels.with(|labels| labels.collapse_aria_label.clone().into_owned()),
                move || cx.collapse(group),
                || {
                    let theme = use_theme();
                    let style = TypedStyle::new().width_px(theme.scaled_control_px(9.0)).height_px(1.5);
                    style.background(theme.text.secondary)
                },
            )
        },
    );
    let maximize = Show::new(has_others, move || {
        control(
            cx.id(format_args!("maximize-{}", group.0)),
            move || {
                cx.labels.with(|labels| {
                    if is_maximized.get() { &labels.restore_aria_label } else { &labels.maximize_aria_label }
                        .clone()
                        .into_owned()
                })
            },
            move || {
                if cx.dock.toggle_maximize(group) {
                    cx.emit(DockAction::Maximized { group: cx.dock.maximized_group() });
                }
            },
            move || {
                let frame = use_theme().text.secondary;
                let style = if is_maximized.get() { square(7.0).background(frame) } else { square(10.0) };
                style.border_width(1.5).border_color(frame).border_radius(2.0)
            },
        )
    });
    Node::new()
        .style(|| {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Stretch)
                .width_pct(100.0)
                .height_pct(100.0)
                .background(theme.surface.subtle)
                .border_bottom_width(1.0)
                .border_bottom_color(theme.border.subtle)
        })
        .child(lead)
        .child(collapse)
        .child(maximize)
}

/// A square that is a picture. It grows with the text beside it.
fn square(px: f32) -> TypedStyle {
    let px = use_theme().scaled_control_px(px);
    TypedStyle::new().width_px(px).height_px(px)
}

/// A small button at the end of a header. `drawn` styles the box that is its picture.
fn control(
    id: String,
    label: impl Fn() -> String + 'static,
    press: impl Fn() + 'static,
    drawn: impl Fn() -> TypedStyle + 'static,
) -> impl View {
    Node::new()
        .debug_id(id.clone())
        .test_id(id)
        .aria(AriaProps::new().role(AriaRole::Button).label(label))
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .style(|| {
            let theme = use_theme();
            small_button(&theme).width_px(theme.scaled_control_px(28.0))
        })
        .on_press(move |_| press())
        .child(Node::new().style(drawn))
}

fn small_button(theme: &Theme) -> TypedStyle {
    let style = TypedStyle::new()
        .flex_row()
        .flex_shrink(0.0)
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .user_select(UserSelect::None);
    with_inner_ring(with_pressable_states(style, theme, theme.surface.subtle, false), theme)
}

/// A title that ends with an ellipsis where the space ends.
fn title_text<M>(text: impl IntoOptTextProp<M>) -> impl View {
    let text = text.into_opt_text_prop().into_copy();
    Node::new()
        .style(|| {
            TypedStyle::new()
                .min_width_px(0.0)
                .overflow_mode(Overflow::Hidden)
                .white_space(WhiteSpace::NoWrap)
                .text_overflow(TextOverflow::Ellipsis)
        })
        .child(Text(move || text.get().unwrap_or_default()))
}

/// The title of the panel in front, instead of tabs.
fn title<K: Clone + Eq + 'static>(
    cx: DockCx<K>,
    row: ReadSignal<GroupRow<K>>,
    group: DockGroupId,
) -> impl View {
    let at = Memo::new(move || {
        cx.dock.tab_rev_signal().get();
        cx.dock.structure_rev_signal().get();
        cx.dock.active_tab_index(group)
    });
    let panel = move || row.with(|row| row.panels.get(at.get()).map(|panel| panel.id.clone()));
    let text = move || row.with(|row| row.panels.get(at.get()).map(|panel| panel.title.clone()));
    let id = cx.id(format_args!("title-{}", group.0));
    let node = Node::new()
        .debug_id(id.clone())
        .test_id(id)
        .aria(AriaProps::new().role(AriaRole::Button).label(text).key_shortcuts("Space"))
        .with(InteractionProps::new().tab_index(0i16))
        .style(move || {
            let theme = use_theme();
            let style = TypedStyle::new()
                .flex_row()
                .flex_grow(1.0)
                .flex_basis_px(0.0)
                .min_width_px(0.0)
                .align_items(FlexAlign::Center)
                .padding_xy(theme.spacing.sm, 0.0)
                .font_size(theme.typography.label.size)
                .font_weight(600)
                .color(theme.text.primary)
                .cursor(CursorKind::Grab)
                .user_select(UserSelect::None)
                .touch_action(TouchAction::PAN_X);
            with_inner_ring(style, &theme)
        })
        .child(title_text(text));
    cx.grip(node, panel)
}

fn tabs<K: Clone + Eq + Hash + 'static>(
    cx: DockCx<K>,
    row: ReadSignal<GroupRow<K>>,
    group: DockGroupId,
) -> impl View {
    let id = cx.id(format_args!("tablist-{}", group.0));
    let each = move || {
        row.with(|row| {
            let panels = row.panels.iter().cloned().enumerate();
            panels.map(|(at, panel)| Tab { panel, at }).collect::<Vec<_>>()
        })
    };
    Node::new()
        .debug_id(id.clone())
        .test_id(id)
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .label(move || cx.labels.with(|labels| labels.tablist_label(group)))
                .orientation(AriaOrientation::Horizontal),
        )
        .with(InteractionProps::new().roving_focus_group(true))
        .with(ScrollProps::new().axes(ScrollAxes::Horizontal).scrollbars(Scrollbars::Never))
        .style(|| {
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Stretch)
                .flex_grow(1.0)
                .flex_basis_px(0.0)
                .min_width_px(0.0)
        })
        .child(For::new(
            each,
            |tab: &Tab<K>| tab.panel.id.clone(),
            move |tab: ReadSignal<Tab<K>>| self::tab(cx, tab, group),
        ))
}

fn tab<K: Clone + Eq + 'static>(
    cx: DockCx<K>,
    tab: ReadSignal<Tab<K>>,
    group: DockGroupId,
) -> impl View {
    let at = move || tab.with(|tab| tab.at);
    let panel = move || tab.with(|tab| tab.panel.id.clone());
    let is_active = Memo::new(move || {
        cx.dock.tab_rev_signal().get();
        cx.dock.structure_rev_signal().get();
        cx.dock.active_tab_index(group) == at()
    });
    let is_dragged = Memo::new(move || {
        cx.dock.drag.with(|drag| drag.as_ref().is_some_and(|drag| drag.panel_id == panel()))
    });
    let id = move || Some(cx.id(format_args!("tab-{}-{}", group.0, at())));
    let background = move || {
        let theme = use_theme();
        if is_active.get() { theme.surface.base } else { theme.surface.subtle }
    };

    let button = Node::new()
        .debug_id(id)
        .test_id(id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Tab)
                .selected(move || {
                    Some(if is_active.get() { AriaTriState::True } else { AriaTriState::False })
                })
                .controls(move || Some(cx.id(format_args!("panel-{}-{}", group.0, at()))))
                .key_shortcuts("Space"),
        )
        .with(InteractionProps::new().tab_index(move || if is_active.get() { 0i16 } else { -1i16 }))
        .style(move || {
            let theme = use_theme();
            let style = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .min_width_px(0.0)
                .max_width_px(theme.scaled_control_px(200.0))
                .padding_xy(theme.spacing.sm, 0.0)
                .font_size(theme.typography.label.size)
                .color(if is_active.get() { theme.text.primary } else { theme.text.secondary })
                .opacity(if is_dragged.get() { 0.5 } else { 1.0 })
                .user_select(UserSelect::None)
                .touch_action(TouchAction::PAN_X);
            with_inner_ring(with_pressable_states(style, &theme, background(), false), &theme)
        })
        .on_press(move |_| {
            // Letting go of a panel that was dragged is not a click.
            if !cx.grab.with(|grab| matches!(grab, Grab::Dragged)) {
                cx.activate(&untrack(panel));
            }
        })
        .on_key(InteractionEvent::KeyDown, move |ev_cx| {
            let ev = ev_cx.event();
            if ev.is_composing() || ev.meta() || ev.alt() || cx.is_arranging() {
                return;
            }
            let panel = untrack(panel);
            let is_close = match ev.key() {
                "Delete" => !ev.ctrl(),
                "w" | "W" => ev.ctrl(),
                _ => false,
            };
            let is_mine = if is_close {
                cx.close(&panel);
                true
            } else {
                !ev.ctrl() && cx.tab_key(&panel, ev.key(), ev.shift())
            };
            if is_mine {
                ev_cx.prevent_default();
                ev_cx.stop_propagation();
            }
        })
        .child(title_text(move || Some(tab.with(|tab| tab.panel.title.clone()))));

    let close = Show::new(
        move || tab.with(|tab| tab.panel.closable),
        move || {
            let id = move || Some(cx.id(format_args!("close-{}-{}", group.0, at())));
            Node::new()
                .debug_id(id)
                .test_id(id)
                .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                    let title = tab.with(|tab| tab.panel.title.clone());
                    cx.labels.with(|labels| labels.close_label(&title))
                }))
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .style(|| {
                    let theme = use_theme();
                    small_button(&theme)
                        .width_px(theme.scaled_control_px(24.0))
                        .font_size(theme.typography.label.size)
                        .color(theme.text.tertiary)
                })
                .on_press(move |ev| {
                    ev.stop_propagation();
                    cx.close(&untrack(panel));
                })
                .child(Text("×"))
        },
    );

    Node::new()
        .aria(AriaProps::new().role(AriaRole::Presentation))
        .style(move || {
            TypedStyle::new()
                .flex_row()
                .flex_shrink(0.0)
                .align_items(FlexAlign::Stretch)
                .background(background())
                .border_right_width(1.0)
                .border_right_color(use_theme().border.subtle)
        })
        .child(cx.grip(button, move || Some(panel())))
        .child(close)
}
