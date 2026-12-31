//! Roving-focus tab strip, indicator and bottom accessory.

use nativeview_abi::{
    Dimension, FlexAlign, FlexJustify, InteractionEvent, SemanticColor as Color, key_names::*,
};
use nativeview_reactive::{LocalSignal, create_effect};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, AriaTriState, Display, Interaction, Overflow,
};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    AnyView, AriaProps, Node, SafeArea, SafeAreaEdges, Show, Text, table_effect, use_safe_area_insets, use_style_env,
    use_theme_values,
};

use super::{Motion, TabBarController};
use crate::view_ui::insets::side;
use crate::{Routable, SplitColumnWidths, TabBadge, TabBarAccessory, TabNavigator};

const TARGET_HEIGHT: f32 = 44.;

/// Draws the icon of a tab.
pub(super) type Icons<T> = Box<dyn Fn(T) -> AnyView>;

/// Where the parts of a tab stand.
#[derive(Clone, Copy, PartialEq)]
enum Arrangement {
    /// The name in the middle, behind the icon if there is one.
    Row,
    /// The icon above a small name.
    Stacked,
    /// A line of a sidebar: both begin at the start, and a badge is at the end.
    Line,
}

impl Arrangement {
    fn of(bar: TabBarController, has_icon: bool) -> Self {
        match (bar.is_sidebar(), bar.bottom && has_icon) {
            (true, _) => Self::Line,
            (false, true) => Self::Stacked,
            (false, false) => Self::Row,
        }
    }
}

fn destination(key: &str, from: usize, bar: TabBarController) -> Option<usize> {
    let vertical = bar.is_sidebar();
    let count = bar.count.max(1);
    let forward = match key {
        HOME => return Some(0),
        END => return Some(count.saturating_sub(1)),
        ARROW_LEFT | ARROW_RIGHT if !vertical => (key == ARROW_RIGHT) ^ bar.motion.rtl(),
        ARROW_UP | ARROW_DOWN if vertical => key == ARROW_DOWN,
        _ => return None,
    };
    Some(if forward {
        (from + 1) % count
    } else {
        (from + count - 1) % count
    })
}

fn badge_view(badge: &TabBadge) -> Option<Node> {
    let mark = badge.label()?.into_owned();
    let dot = *badge == TabBadge::Dot;
    let label = (!dot).then(|| {
        Text(mark).style(move || {
            let t = use_theme_values();
            TypedStyle::new()
                .color(t.color(Color::PrimaryForeground))
                .font_weight(600)
                .font_size(3. * t.spacing_unit * use_style_env().sanitized_text_scale())
        })
    });
    Some(
        Node::new()
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let t = use_theme_values();
                let size = t.spacing_unit * if dot { 2. } else { 5. };
                TypedStyle::new()
                    .min_width_px(size)
                    .min_height_px(size)
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::Center)
                    .padding_x(if dot { 0. } else { t.spacing_unit })
                    .radius(size / 2.)
                    .background(t.color(Color::Primary))
            })
            .child(label),
    )
}

fn trigger<T: Copy + Ord + 'static, R: Routable>(
    tabs: TabNavigator<T, R>,
    bar: TabBarController,
    index: usize,
    item: (&str, &TabBadge, Option<AnyView>),
    activity: &str,
    request: LocalSignal<Option<usize>>,
    compact: Motion,
) -> Node {
    let (label, badge, icon) = item;
    let has_icon = icon.is_some();
    let arrangement = move || Arrangement::of(bar, has_icon);
    let selected = move || bar.active.try_read().ok() == Some(index as u32);
    let accessible = badge
        .description_with(activity)
        .map_or_else(|| label.to_owned(), |d| format!("{label}, {d}"));
    let panel = bar.panel_id();
    Node::new()
        .test_id(format!("nv-tab-{index}"))
        .debug_id(bar.tab_id(index))
        .aria(
            AriaProps::new()
                .role(AriaRole::Tab)
                .label(accessible)
                .controls(move || selected().then(|| panel.clone()))
                .selected(move || {
                    if selected() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    }
                }),
        )
        .with(table_effect(
            move || {
                (
                    selected(),
                    request.try_with(|v| *v == Some(index)).unwrap_or(false),
                )
            },
            move |tx, node, &(active, focus)| {
                tx.edit::<Interaction>(node)
                    .focusable(true)
                    .tab_index(Some(if active { 0 } else { -1 }));
                if active && focus {
                    let _ = request.try_set(None);
                    nativeview_view::request_focus(tx, node);
                }
            },
        ))
        .on_press(move |_| {
            if request.try_set(None).is_ok() && tabs.state.is_alive() {
                let _ = tabs.switch_tab_by_index(index);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let e = cx.event();
            if e.is_composing()
                || e.ctrl()
                || e.alt()
                || e.meta()
                || e.shift()
                || !request.is_alive()
                || !tabs.state.is_alive()
            {
                return;
            }
            let activate = matches!(e.key(), ENTER | SPACE);
            let next = if activate {
                index
            } else if let Some(i) = destination(e.key(), index, bar) {
                i
            } else {
                return;
            };
            let repeat = e.repeat();
            cx.prevent_default();
            cx.stop_propagation();
            if (activate && repeat) || (!activate && next == index) {
                return;
            }
            if tabs.switch_tab_by_index(next).is_ok() {
                let _ = request.try_set(Some(next));
            }
        })
        .style(move || {
            let t = use_theme_values();
            let u = t.spacing_unit;
            let arrangement = arrangement();
            let color = match (selected(), arrangement) {
                (true, Arrangement::Stacked) => Color::Primary,
                (true, _) => Color::Foreground,
                (false, _) => Color::MutedForeground,
            };
            let is_filled = arrangement == Arrangement::Line && selected();
            // It shows on a bar of any color. The tab that is open keeps its own.
            let hover = t.color(Color::Foreground).with_alpha(0x10);
            let mut style = TypedStyle::new()
                .align(FlexAlign::Center)
                .justify(FlexJustify::Center)
                .min_width_px(0.)
                .color(t.color(color))
                .on_hover_with(|p| if is_filled { p } else { p.bg(hover) })
                .on_active_with(|p| p.bg(t.color(Color::Accent)))
                .on_focus_visible_with(|p| {
                    p.outline(u / 2., t.color(Color::Primary))
                        .outline_offset(-u / 2.)
                });
            let bar_height = TARGET_HEIGHT + 2. * u * (1. - compact.progress());
            match arrangement {
                Arrangement::Line => {
                    // A finger needs more room than a pointer.
                    let height = if use_style_env().coarse_pointer { TARGET_HEIGHT } else { 9. * u };
                    style = style
                        .justify(FlexJustify::FlexStart)
                        .gap(3. * u)
                        .min_height_px(height)
                        .padding_xy(3. * u, u)
                        .radius(t.base_radius);
                    if is_filled {
                        style = style.background(t.color(Color::Accent));
                    }
                    style.flex_row()
                }
                Arrangement::Stacked => {
                    style.flex(1.).flex_col().gap(u / 2.).min_height_px(bar_height).padding_xy(u, 1.5 * u)
                }
                Arrangement::Row => {
                    let gap = if has_icon { 2. * u } else { u };
                    style.flex(1.).flex_row().gap(gap).min_height_px(bar_height).padding_xy(u, u)
                }
            }
        })
        .child(icon.map(|icon| {
            let badge = badge.clone();
            Node::new()
                .aria(AriaProps::new().hidden(true))
                .style(TypedStyle::new().flex_shrink(0.).position_relative())
                .child(icon)
                // Below the name, it would push both of them up.
                .child(Show::new(move || arrangement() == Arrangement::Stacked, move || {
                    badge_view(&badge).map(|badge| {
                        Node::new()
                            .style(move || {
                                let (u, half) = (use_theme_values().spacing_unit, Dimension::Percent(50.));
                                // Its middle is at the upper corner of the icon.
                                let style = TypedStyle::new().position_absolute().inset_top_px(-1.5 * u);
                                if bar.motion.rtl() { style.inset_right(half) } else { style.inset_left(half) }
                            })
                            .child(badge)
                    })
                }))
        }))
        .child(Text(label.to_owned()).style(move || {
            let t = use_theme_values();
            let arrangement = arrangement();
            let size = if arrangement == Arrangement::Stacked { 2.75 } else { 3.5 };
            let style = TypedStyle::new()
                .font_size(size * t.spacing_unit * use_style_env().sanitized_text_scale())
                .font_weight(if selected() { 600 } else { 500 })
                .flex_shrink(1.);
            if arrangement == Arrangement::Line { style.flex_grow(1.).min_width_px(0.) } else { style }
        }))
        .child(Show::new(move || arrangement() != Arrangement::Stacked, {
            let badge = badge.clone();
            move || badge_view(&badge)
        }))
}

pub(super) struct Labels {
    pub sections: std::borrow::Cow<'static, str>,
    pub activity: std::borrow::Cow<'static, str>,
}

impl Default for Labels {
    fn default() -> Self {
        Self {
            sections: "Sections".into(),
            activity: "New activity".into(),
        }
    }
}

pub(super) fn strip<T: Copy + Ord + 'static, R: Routable>(
    tabs: TabNavigator<T, R>,
    bar: TabBarController,
    accessory: Option<AnyView>,
    labels: Labels,
    icon: Option<Icons<T>>,
) -> SafeArea {
    let has_icons = icon.is_some();
    let request = LocalSignal::new(None);
    let list_width = LocalSignal::new(0.);
    let compact = Motion::new(2, 0, bar.motion.options().unwrap_or_default(), false);
    create_effect(move || {
        compact.settle(usize::from(bar.accessory() == TabBarAccessory::Minimized))
    });
    let items = tabs
        .state
        .try_with_untracked(|state| {
            state
                .borrow()
                .bar_items()
                .enumerate()
                .map(|(i, (key, label, badge))| {
                    trigger(
                        tabs,
                        bar,
                        i,
                        (label, badge, icon.as_ref().map(|icon| icon(key))),
                        &labels.activity,
                        request,
                        compact,
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let indicator = Node::new()
        .test_id("nv-tab-indicator")
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            // Elsewhere the color says enough.
            if Arrangement::of(bar, has_icons) != Arrangement::Row {
                return TypedStyle::new().display(Display::None);
            }
            let t = use_theme_values();
            let track = list_width.get() / bar.count.max(1) as f32;
            let position = if bar.motion.rtl() {
                bar.count.saturating_sub(1) as f32 - bar.progress()
            } else {
                bar.progress()
            };
            let style = TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.)
                .height_px(t.spacing_unit / 2.)
                .width_px(track)
                .pointer_events_none()
                .radius(t.spacing_unit)
                .background(t.color(Color::Primary))
                .transform(Transform2D::translate(track * position, 0.));
            if bar.bottom {
                style.inset_top_px(0.)
            } else {
                style.inset_bottom_px(0.)
            }
        });
    let list = Node::new()
        .test_id("nv-tab-list")
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .label(labels.sections.into_owned())
                .orientation(move || {
                    if bar.is_sidebar() {
                        AriaOrientation::Vertical
                    } else {
                        AriaOrientation::Horizontal
                    }
                }),
        )
        .on_layout(move |cx| {
            let w = cx.event().width();
            if w.is_finite() {
                super::measure(list_width, w.max(0.));
            }
        })
        .style(move || {
            let s = TypedStyle::new().position_relative().width_pct(100.);
            if bar.is_sidebar() {
                s.flex_col()
                    .gap(use_theme_values().spacing_unit / 2.)
                    .overflow(Overflow::Scroll)
            } else {
                s.flex_row()
            }
        })
        .children(items)
        .child(indicator);
    let extra = accessory.map(|view| {
        Node::new()
            .test_id("nv-tab-accessory")
            .style(move || {
                if bar.is_sidebar() {
                    return TypedStyle::new().display(Display::None);
                }
                let t = use_theme_values();
                let u = t.spacing_unit;
                TypedStyle::new()
                    .margin_x(2. * u)
                    .margin_bottom(u)
                    .padding_xy(3. * u, u * (3. - 2. * compact.progress()))
                    .background(t.color(Color::Popover))
                    .color(t.color(Color::PopoverForeground))
                    .border(1., t.color(Color::Border))
                    .radius(2. * t.base_radius)
            })
            .child(view)
    });
    SafeArea::new()
        .edges(move || {
            if bar.is_sidebar() {
                SafeAreaEdges::ALL.without(side(bar.motion.rtl()))
            } else if bar.bottom {
                SafeAreaEdges::BOTTOM | SafeAreaEdges::HORIZONTAL
            } else {
                SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL
            }
        })
        .nv_style(move || {
            if !bar.is_sidebar() && bar.accessory() == TabBarAccessory::Hidden {
                return TypedStyle::new().display(Display::None);
            }
            let t = use_theme_values();
            let s = TypedStyle::new()
                .flex_shrink(0.)
                .background(t.color(Color::Card));
            // A line between the bar and the page. At the top, that is where the indicator is.
            let line = t.color(Color::Border);
            if bar.is_sidebar() {
                // In a window that just has room for it, most of that is for the page.
                let widths = SplitColumnWidths::default();
                let notch = use_safe_area_insets().masked(side(!bar.motion.rtl()));
                let notch = notch.left + notch.right;
                let s = s
                    .width_pct(30.)
                    .min_width_px(widths.sidebar_min + notch)
                    .max_width_px(widths.sidebar_ideal + notch)
                    .height_pct(100.)
                    .padding_xy(2. * t.spacing_unit, 2. * t.spacing_unit);
                if bar.motion.rtl() {
                    s.border_left_width(1.).border_left_color(line)
                } else {
                    s.border_right_width(1.).border_right_color(line)
                }
            } else if bar.bottom {
                s.width_pct(100.).border_top_width(1.).border_top_color(line)
            } else {
                s.width_pct(100.)
            }
        })
        .child((extra, list))
}
