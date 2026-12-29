//! Roving-focus tab strip, indicator and bottom accessory.

use nativeview_abi::{
    FlexAlign, FlexJustify, InteractionEvent, SemanticColor as Color, key_names::*,
};
use nativeview_reactive::{LocalSignal, create_effect};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, AriaTriState, Display, Interaction, Overflow,
};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    AnyView, AriaProps, Node, SafeArea, SafeAreaEdges, Text, table_effect, use_style_env,
    use_theme_values,
};

use super::{Motion, TabBarController};
use crate::{Routable, SplitColumnWidths, TabBadge, TabBarAccessory, TabNavigator};

const TARGET_HEIGHT: f32 = 44.;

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
    item: (&str, &TabBadge),
    activity: &str,
    request: LocalSignal<Option<usize>>,
    compact: Motion,
) -> Node {
    let (label, badge) = item;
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
                    super::request_focus(tx, node);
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
            let mut style = TypedStyle::new()
                .flex_row()
                .gap(u)
                .align(FlexAlign::Center)
                .justify(FlexJustify::Center)
                .min_height_px(TARGET_HEIGHT + 2. * u * (1. - compact.progress()))
                .min_width_px(0.)
                .padding_xy(u, u)
                .on_hover_with(|p| p.bg(t.color(Color::Subtle)))
                .on_active_with(|p| p.bg(t.color(Color::Accent)))
                .on_focus_visible_with(|p| {
                    p.outline(u / 2., t.color(Color::Primary))
                        .outline_offset(-u / 2.)
                });
            if bar.is_sidebar() {
                style = style.radius(t.base_radius);
                if selected() {
                    style = style.background(t.color(Color::Accent));
                }
                style
            } else {
                style.flex(1.)
            }
        })
        .child(Text(label.to_owned()).style(move || {
            let t = use_theme_values();
            let color = if selected() {
                Color::Foreground
            } else {
                Color::MutedForeground
            };
            TypedStyle::new()
                .font_size(3.5 * t.spacing_unit * use_style_env().sanitized_text_scale())
                .color(t.color(color))
                .font_weight(if selected() { 600 } else { 500 })
                .flex_shrink(1.)
        }))
        .child(badge_view(badge))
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
) -> SafeArea {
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
                .map(|(i, (label, badge))| {
                    trigger(
                        tabs,
                        bar,
                        i,
                        (label, badge),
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
            if bar.is_sidebar() {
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
                    .gap(use_theme_values().spacing_unit)
                    .overflow(Overflow::Scroll)
            } else if bar.motion.rtl() {
                s.flex_row_reverse()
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
                SafeAreaEdges::ALL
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
            if bar.is_sidebar() {
                s.width_px(SplitColumnWidths::default().sidebar_ideal)
                    .max_width_pct(50.)
                    .height_pct(100.)
                    .padding_xy(2. * t.spacing_unit, 2. * t.spacing_unit)
            } else {
                s.width_pct(100.)
            }
        })
        .child((extra, list))
}
