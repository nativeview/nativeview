//! [`TabView`]: a tab list whose selection indicator springs between tabs (`nativeview-motion`
//! shared `layout_id`) with an optional reactive panel, and [`FilterBar`]: a search input next to
//! a [`TabView`] of categories.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_reactive::LocalSignal;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    AlignSelf, AriaRole, AriaTriState, BoxShadow, CursorKind, FlexWrap, Overflow, PointerEvents,
};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{NativeTextInput, Theme, use_theme, with_input_states};
use std::borrow::Cow;

use nativeview_view::{AnyView, AriaProps, Match, Node, OptTextProp, Show, Text, View};

use crate::render::focusable_mod;
use crate::shell::icons;
use crate::tokens::{
    COMPACT_MAX_PX, PRESS_SCALE, above_indicator, control_radius, count_badge, icon, press_ms,
    row_radius, sliding_fill, sliding_indicator, surface, text,
};

/// One tab of a [`TabView`].
#[derive(Debug, Clone, PartialEq)]
pub struct TabItem<T> {
    /// Value selected by this tab.
    pub value: T,
    /// Visible label (also the accessible name).
    pub label: String,
    /// Trailing count or short badge.
    pub badge: Option<String>,
    /// Optional DOM `id` of the `role="tabpanel"` controlled by this tab (`aria-controls`).
    pub controls: Option<String>,
}

impl<T> TabItem<T> {
    /// A tab selecting `value`, labelled `label`.
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
            badge: None,
            controls: None,
        }
    }

    /// Adds a trailing badge (e.g. an item count).
    #[must_use]
    pub fn badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Associates this tab with an external `tabpanel` DOM id via `aria-controls`.
    #[must_use]
    pub fn controls(mut self, panel_id: impl Into<String>) -> Self {
        self.controls = Some(panel_id.into());
        self
    }
}

/// How the selected tab is marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabIndicator {
    /// A lifted segment inside a filled track (segmented control).
    #[default]
    Segment,
    /// A 2px line under the selected label above a hairline.
    Underline,
}

type Selected<T> = Rc<dyn Fn() -> T>;
type Select<T> = Rc<dyn Fn(T)>;
type Panel<T> = Rc<dyn Fn(&T) -> AnyView>;

/// A tab list (`role="tablist"`) with arrow-key / Home / End selection and a spring-animated
/// selection indicator, optionally followed by the selected value's panel.
///
/// `id` prefixes test ids (`{id}-tab-{label-slug}`, `{id}-panel`) and names the indicator's
/// `layout_id`, so it must be unique among mounted tab views.
pub struct TabView<T: Clone + PartialEq + 'static> {
    id: String,
    label: String,
    items: Vec<TabItem<T>>,
    selected: Selected<T>,
    on_select: Select<T>,
    indicator: TabIndicator,
    wrap: bool,
    compact: bool,
    panel: Option<Panel<T>>,
}

fn slug(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

impl<T: Clone + PartialEq + 'static> TabView<T> {
    /// A tab view reading the selection from `selected` and reporting presses to `on_select`
    /// (e.g. route-driven tabs). `label` is the tab list's accessible name.
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        items: Vec<TabItem<T>>,
        selected: impl Fn() -> T + 'static,
        on_select: impl Fn(T) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items,
            selected: Rc::new(selected),
            on_select: Rc::new(on_select),
            indicator: TabIndicator::default(),
            wrap: false,
            compact: false,
            panel: None,
        }
    }

    /// A tab view bound to `signal`.
    pub fn bound(
        id: impl Into<String>,
        label: impl Into<String>,
        items: Vec<TabItem<T>>,
        signal: LocalSignal<T>,
    ) -> Self {
        Self::new(
            id,
            label,
            items,
            move || signal.get(),
            move |v| signal.set(v),
        )
    }

    /// Selection indicator style.
    #[must_use]
    pub fn indicator(mut self, indicator: TabIndicator) -> Self {
        self.indicator = indicator;
        self
    }

    /// Allows the tab list to wrap across multiple rows instead of horizontally scrolling.
    #[must_use]
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// Uses compact padding and caption typography for narrow containers such as live stages.
    #[must_use]
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// Renders `render(&selected)` below the tab list (`role="tabpanel"`), remounted on change.
    #[must_use]
    pub fn panels<V: View + 'static>(mut self, render: impl Fn(&T) -> V + 'static) -> Self {
        self.panel = Some(Rc::new(move |v| AnyView::new(render(v))));
        self
    }

    /// Test id and DOM id (`aria-labelledby` target) of tab `index`.
    fn tab_id(&self, index: usize) -> String {
        format!("{}-tab-{}", self.id, slug(&self.items[index].label))
    }

    fn panel_id(&self) -> String {
        format!("{}-panel", self.id)
    }

    fn tab(&self, index: usize) -> AnyView {
        let item = &self.items[index];
        let tab_id = self.tab_id(index);
        let aria = AriaProps::new()
            .role(AriaRole::Tab)
            .label(item.label.clone());
        let controls = item
            .controls
            .clone()
            .or_else(|| self.panel.is_some().then(|| self.panel_id()));
        let aria = match controls {
            Some(ctrl) => aria.controls(ctrl),
            None => aria,
        };
        let values: Rc<[T]> = self.items.iter().map(|i| i.value.clone()).collect();
        let value = item.value.clone();
        let (selected, on_select) = (Rc::clone(&self.selected), Rc::clone(&self.on_select));
        let is_selected = {
            let (selected, value) = (Rc::clone(&selected), value.clone());
            move || selected() == value
        };
        // The indicator's `layout_id` doubles as its test id.
        let layout_id = format!("{}-indicator", self.id);
        let indicator_test_id = layout_id.clone();
        let indicator = self.indicator;
        let compact = self.compact;
        let color = {
            let is_selected = is_selected.clone();
            move |t: &Theme| {
                if is_selected() {
                    t.text.primary
                } else {
                    t.text.secondary
                }
            }
        };
        let press_select = Rc::clone(&on_select);
        let selected_aria = is_selected.clone();
        let fill = move || match indicator {
            TabIndicator::Segment => sliding_fill(&layout_id, |t| {
                // Neutral lifted segment; its 1px edge keeps a 3:1 boundary (WCAG 1.4.11).
                TypedStyle::new()
                    .bg(surface::elevated(t))
                    .border(1.0, t.border.strong)
                    .radius(row_radius(t))
            }),
            // On the tab's bottom edge, over the tab list's inset hairline (a negative inset
            // would fall outside the scrolling tab list and clip).
            TabIndicator::Underline => sliding_indicator(&layout_id, |t| {
                TypedStyle::new()
                    .inset_left_px(8.0)
                    .inset_right_px(8.0)
                    .inset_bottom_px(0.0)
                    .height_px(2.0)
                    .radius(1.0)
                    .bg(t.text.primary)
            }),
        };
        let label_color = color.clone();
        AnyView::new(
            Node::new()
                .test_id(tab_id.clone())
                .debug_id(tab_id)
                .aria(aria.selected(move || {
                    Some(if selected_aria() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }))
                .with(focusable_mod())
                .style(move || {
                    let theme = use_theme();
                    let (hover, focus) = (theme.text.primary, theme.border.focus);
                    TypedStyle::new()
                        .position_relative()
                        .flex_row()
                        .flex_shrink(0.0)
                        .align_items(FlexAlign::Center)
                        .gap(if compact { 4.0 } else { 6.0 })
                        .padding_xy(
                            if compact { 7.0 } else { 10.0 },
                            if indicator == TabIndicator::Segment {
                                if compact { 3.0 } else { 4.0 }
                            } else {
                                8.0
                            },
                        )
                        .radius(row_radius(&theme))
                        .cursor(CursorKind::Pointer)
                        .color(color(&theme))
                        .transition_all()
                        .duration_ms(press_ms(&theme))
                        .ease_out()
                        .on_hover_with(|p| p.color(hover))
                        .on_active_with(|p| p.scale(PRESS_SCALE))
                        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(1.0))
                })
                .on_press(move |_| press_select(value.clone()))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let current = values.iter().position(|v| *v == selected()).unwrap_or(0);
                    let last = values.len().saturating_sub(1);
                    let next = match cx.event().key() {
                        "ArrowRight" | "ArrowDown" => {
                            Some(if current >= last { 0 } else { current + 1 })
                        }
                        "ArrowLeft" | "ArrowUp" => {
                            Some(if current == 0 { last } else { current - 1 })
                        }
                        "Home" => Some(0),
                        "End" => Some(last),
                        "Enter" | " " | "Space" => Some(index),
                        _ => None,
                    };
                    if let Some(next) = next {
                        cx.stop_propagation();
                        on_select(values[next].clone());
                    }
                })
                .child(Show::new(is_selected, move || {
                    fill().test_id(indicator_test_id.clone())
                }))
                .child(Text(item.label.clone()).style(move || {
                    let theme = use_theme();
                    let size = if compact {
                        theme.typography.caption.size
                    } else {
                        theme.typography.ui.size
                    };
                    above_indicator(text(size, 500, label_color(&theme)))
                }))
                .child(item.badge.clone().map(|b| {
                    Node::new()
                        .style(above_indicator(TypedStyle::new()))
                        .child(count_badge(b))
                })),
        )
    }

    /// The tab list without panels.
    pub fn tab_list(&self) -> Node {
        let tabs: Vec<AnyView> = (0..self.items.len()).map(|i| self.tab(i)).collect();
        let indicator = self.indicator;
        let wrap = self.wrap;
        Node::new()
            .test_id(format!("{}-tabs", self.id))
            .aria(
                AriaProps::new()
                    .role(AriaRole::TabList)
                    .label(self.label.clone()),
            )
            .style(move || {
                let theme = use_theme();
                let row = TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .min_width_px(0.0);
                let row = if wrap {
                    row.flex_wrap(FlexWrap::Wrap)
                } else {
                    row.overflow_x(Overflow::Auto)
                };
                match indicator {
                    TabIndicator::Segment => row
                        .align_self(AlignSelf::FlexStart)
                        .max_width_pct(100.0)
                        .gap(2.0)
                        .padding(2.0)
                        .radius(control_radius(&theme))
                        .bg(surface::sidebar(&theme))
                        .border(1.0, theme.border.subtle),
                    // Inset bottom hairline the 2px underline indicator sits on.
                    TabIndicator::Underline => {
                        let c = theme.border.subtle;
                        row.width_pct(100.0).gap(4.0).box_shadows([BoxShadow::new(
                            0.0,
                            -1.0,
                            0.0,
                            Rgba::new(c.r, c.g, c.b, c.a),
                        )
                        .inset()])
                    }
                }
            })
            .children(tabs)
    }

    /// The tab list and, when [`Self::panels`] is set, the selected panel (`role="tabpanel"`),
    /// for layouts that place them apart (e.g. tabs inside a header card).
    pub fn split(self) -> (Node, Option<Node>) {
        let list = self.tab_list();
        let panel_id = self.panel_id();
        let tab_ids: Vec<(T, String)> = (0..self.items.len())
            .map(|i| (self.items[i].value.clone(), self.tab_id(i)))
            .collect();
        let selected = Rc::clone(&self.selected);
        let panel = self.panel.map(|panel| {
            let labelled_selected = Rc::clone(&selected);
            let labelled_by = OptTextProp::Derived(Box::new(move || {
                let current = labelled_selected();
                tab_ids
                    .iter()
                    .find(|(v, _)| *v == current)
                    .map(|(_, id)| Cow::Owned(id.clone()))
            }));
            Node::new()
                .test_id(panel_id.clone())
                .debug_id(panel_id)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::TabPanel)
                        .labelled_by(labelled_by),
                )
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col(),
                )
                .child(Match::new(move || selected(), move |v: &T| panel(v)))
        });
        (list, panel)
    }

    /// The tab list followed by the selected panel (when [`Self::panels`] is set).
    pub fn build(self) -> Node {
        let id = self.id.clone();
        match self.split() {
            (list, None) => list,
            (list, Some(panel)) => Node::new()
                .test_id(id)
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
                .child(list)
                .child(panel),
        }
    }
}

/// A search input followed by category tabs; stacks vertically on compact viewports.
pub struct FilterBar<C: Clone + PartialEq + 'static> {
    id: String,
    placeholder: String,
    query: LocalSignal<String>,
    categories: TabView<C>,
}

impl<C: Clone + PartialEq + 'static> FilterBar<C> {
    /// A filter bar writing the typed text to `query` next to `categories`.
    pub fn new(
        id: impl Into<String>,
        placeholder: impl Into<String>,
        query: LocalSignal<String>,
        categories: TabView<C>,
    ) -> Self {
        Self {
            id: id.into(),
            placeholder: placeholder.into(),
            query,
            categories,
        }
    }

    /// The filter bar node.
    pub fn build(self) -> Node {
        let search = filter_field(format!("{}-search", self.id), self.placeholder, self.query)
            .style(
                TypedStyle::new()
                    .position_relative()
                    .flex_row()
                    .flex_grow(1.0)
                    .min_width_px(180.0),
            );
        Node::new()
            .test_id(self.id)
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(12.0)
                    .at(
                        MediaQuery::max_width(COMPACT_MAX_PX),
                        RowPatch::new().flex_col().align_items(FlexAlign::Stretch),
                    ),
            )
            .child(search)
            .child(self.categories.tab_list())
    }
}

/// Search field (magnifier icon, Escape clears) writing what is typed to `query`; the caller
/// sizes the returned node.
pub(crate) fn filter_field(
    input_id: String,
    placeholder: String,
    query: LocalSignal<String>,
) -> Node {
    Node::new()
        .child(
            NativeTextInput::new()
                .id(input_id.clone())
                .test_id(input_id)
                .accessibility_role(AriaRole::SearchBox)
                .accessibility_label(placeholder.clone())
                .placeholder(placeholder)
                .value(move || query.get())
                .nv_style(move || {
                    let theme = use_theme();
                    let bg = surface::elevated(&theme);
                    Some(with_input_states(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .height_px(34.0)
                            .padding_left(32.0)
                            .padding_right(10.0)
                            .radius(control_radius(&theme))
                            .border(1.0, theme.border.default)
                            .bg(bg)
                            .color(theme.text.primary)
                            .font_size(theme.typography.ui.size),
                        &theme,
                        bg,
                        false,
                        false,
                    ))
                })
                .on_change(move |next: String| query.set(next))
                .on_key_down(Rc::new(move |cx| {
                    if matches!(cx.event().key(), "Escape" | "Esc") && !query.with(String::is_empty)
                    {
                        cx.stop_propagation();
                        query.set(String::new());
                    }
                })),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(11.0)
                        .inset_top_px(10.0)
                        .pointer_events(PointerEvents::None),
                )
                .child(icon(icons::SEARCH, 14.0, |t| t.text.tertiary)),
        )
}
