//! Adaptive tab shell over the enclosing Tabs provider and retained outlet.

use std::{marker::PhantomData, rc::Rc};

use nativeview_interop::traits::{KeyboardInsets, SafeAreaEdges, use_trait};
use nativeview_reactive::{
    LocalSignal, Memo, Signal, create_child_scope, create_effect, current_scope_id, in_scope,
    provide_context, try_use_context,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Scroll;
use nativeview_tables::tables::{AriaRole, Display, Overflow};
use nativeview_view::{AnyView, AriaProps, ChildTarget, MountCx, Node, View};
use nativeview_view::{Modifier, TypedEventModifier};

use super::{Motion, bar};
use crate::view_ui::insets::{beside, side};
use crate::{
    EdgeSwipeConfig, ModalHost, Outlet, Routable, RouteEntry, TabBarAccessory, TabBarAdaptation,
    TabBarMinimizeBehavior, TabBarScroll, TabNavigator, try_use_back_gesture,
    try_use_tab_navigator, use_active_screen_chrome,
};

/// Reactive presentation of the nearest tab shell. The enclosing [`TabNavigator`]
/// continues to own selection, leave guards and all navigation history.
#[derive(Clone, Copy)]
pub struct TabBarController {
    pub(super) active: Signal<u32>,
    pub(super) motion: Motion,
    pub(super) count: usize,
    pub(super) scope: u32,
    pub(super) bottom: bool,
    sidebar: Memo<bool>,
    accessory: Memo<TabBarAccessory>,
    scroll: LocalSignal<TabBarScroll>,
    width: LocalSignal<f32>,
}

impl TabBarController {
    /// Continuous indicator coordinate, including interactive drags and spring settling.
    pub fn progress(self) -> f32 {
        self.motion.progress()
    }

    /// Whether the controls currently occupy a leading column.
    pub fn is_sidebar(self) -> bool {
        self.sidebar.try_read().unwrap_or(false)
    }

    /// Accessory mode, reactive to screen options, scroll, layout and keyboard changes.
    pub fn accessory(self) -> TabBarAccessory {
        self.accessory.try_read().unwrap_or(TabBarAccessory::Hidden)
    }

    /// The edges of the window that the bar has, and the pages do not.
    fn edges(self) -> SafeAreaEdges {
        match (self.is_sidebar(), self.accessory(), self.bottom) {
            (true, ..) => side(!self.motion.rtl()),
            (_, TabBarAccessory::Hidden, _) => SafeAreaEdges::NONE,
            (_, _, true) => SafeAreaEdges::BOTTOM,
            _ => SafeAreaEdges::TOP,
        }
    }

    /// Feed an external scroll source when the scroll view is outside the tab panel.
    pub fn scroll_by(self, dy: f32) {
        let _ = self.scroll.try_write(|scroll| scroll.scroll_by(dy));
    }

    /// Bind a scroll container mounted after its route, such as a deferred list.
    /// Scroll events are target-only. Track each container's offset independently.
    pub fn scroll_source(self) -> impl Modifier {
        let focused = crate::try_use_is_focused();
        let last = std::cell::Cell::new(None::<f32>);
        let height = Rc::new(std::cell::Cell::new(0.));
        let measured = height.clone();
        let layout = TypedEventModifier::<nativeview_tables::tables::Layout> {
            event: nativeview_abi::LayoutEvent::Layout,
            listener: Rc::new(move |cx| {
                let h = cx.event().height();
                measured.set(if h.is_finite() { h.max(0.) } else { 0. });
            }),
        };
        let scroll = TypedEventModifier::<Scroll> {
            event: nativeview_abi::ScrollEvent::Scroll,
            listener: Rc::new(move |cx| {
                let e = cx.event();
                let viewport = height.get();
                let max = e.height() - viewport;
                if !max.is_finite() || max <= 0. || viewport <= 0. || !e.y().is_finite() {
                    last.set(None);
                    return;
                }
                let y = e.y().clamp(0., max);
                // Seed restored offsets without treating them as a user scroll.
                // Clamp both samples to the new range when the bar changes height.
                if let Some(previous) = last.replace(Some(y))
                    && focused.is_none_or(|f| f.try_read().unwrap_or(false))
                {
                    self.scroll_by(y - previous.min(max));
                }
            }),
        };
        (layout, scroll)
    }

    pub(super) fn tab_id(self, index: usize) -> String {
        format!("nv-tabs-{}-{index}", self.scope)
    }

    pub(super) fn panel_id(self) -> String {
        format!("nv-tabs-{}-panel", self.scope)
    }

    pub(crate) fn translation(self, neighbor: bool) -> f32 {
        let (Ok(false), Ok(index), Ok(width)) = (
            self.sidebar.try_read(),
            self.active.try_read(),
            self.width.try_with(|&w| w),
        ) else {
            return 0.;
        };
        let delta = self.motion.position() - index as f32;
        let offset = if neighbor { delta.signum() } else { 0. };
        let direction = if self.motion.rtl() { -1. } else { 1. };
        (offset - delta) * width * direction
    }
}

/// Read the nearest adaptive tab bar from a panel, accessory or custom control.
pub fn try_use_tab_bar() -> Option<TabBarController> {
    try_use_context()
}

/// Connect an outer retained outlet to the tab provider that owns it. A nested router
/// uses a distinct gesture signal and cannot accidentally inherit the parent pager.
#[derive(Clone)]
pub(crate) struct Pager<R: Routable> {
    pub owner: Signal<f32>,
    pub bar: TabBarController,
    adjacent: Memo<Option<usize>>,
    entry: Rc<dyn Fn(usize) -> Option<RouteEntry<R>>>,
}

impl<R: Routable> Pager<R> {
    pub fn neighbor(&self) -> Option<RouteEntry<R>> {
        (self.entry)(self.adjacent.get()?)
    }

    fn install<T: Copy + Ord + 'static>(tabs: TabNavigator<T, R>, bar: TabBarController) {
        let Some(back) = try_use_back_gesture() else {
            return;
        };
        let adjacent = Memo::new(move || {
            if bar.sidebar.try_read().ok()? {
                return None;
            }
            let index = bar.active.try_read().ok()? as usize;
            let position = bar.progress();
            if position > index as f32 && index < bar.count.saturating_sub(1) {
                Some(index + 1)
            } else if position < index as f32 {
                index.checked_sub(1)
            } else {
                None
            }
        });
        provide_context(Self {
            owner: back.progress_signal(),
            bar,
            adjacent,
            entry: Rc::new(move |i| {
                tabs.state
                    .try_with_untracked(|state| {
                        state.try_borrow().ok()?.tab_current_entry(i).cloned()
                    })
                    .ok()
                    .flatten()
            }),
        });
    }
}

/// A swipeable top tab bar and lazy, retained panels. Mount as the child of [`crate::Tabs`].
/// `Tabs` provides the labels and badge data through [`crate::TabSpec`].
pub struct TopTabNavigator<T, R> {
    options: EdgeSwipeConfig,
    swipeable: Option<bool>,
    labels: bar::Labels,
    icon: Option<bar::Icons<T>>,
    adaptation: TabBarAdaptation,
    bottom: bool,
    accessory: Option<AnyView>,
    hide_on_keyboard: bool,
    behavior: TabBarMinimizeBehavior,
    marker: PhantomData<(T, R)>,
}

/// Material-style top tabs share the same pager, gestures and accessibility model.
pub type MaterialTopTabNavigator<T, R> = TopTabNavigator<T, R>;

impl<T, R> Default for TopTabNavigator<T, R> {
    fn default() -> Self {
        Self {
            options: EdgeSwipeConfig::default(),
            swipeable: None,
            labels: bar::Labels::default(),
            icon: None,
            adaptation: TabBarAdaptation::default(),
            bottom: false,
            accessory: None,
            hide_on_keyboard: false,
            behavior: TabBarMinimizeBehavior::Automatic,
            marker: PhantomData,
        }
    }
}

impl<T, R> TopTabNavigator<T, R> {
    /// Show horizontal tabs above the outlet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Accessible name of the tab list.
    pub fn aria_label(mut self, text: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.labels.sections = text.into();
        self
    }

    /// Localized description for all dot badges in this strip.
    pub fn activity_label(mut self, text: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.labels.activity = text.into();
        self
    }

    /// Draws an icon for each tab: beside its name in a sidebar or a bar at the top, and above it in a bar at the bottom.
    /// It has the color of the name, and screen readers only get the name.
    pub fn icon<V: View + 'static>(mut self, icon: impl Fn(T) -> V + 'static) -> Self {
        self.icon = Some(Box::new(move |tab| AnyView::new(icon(tab))));
        self
    }

    /// Place the strip below the outlet on compact windows.
    pub fn bottom(mut self) -> Self {
        self.bottom = true;
        self
    }

    /// Whether a swipe on a page goes to the tab beside it. It does by default with a bar at the top. With one at the
    /// bottom it does not, as in other apps on phones: there, a swipe belongs to what is on the page.
    pub fn swipeable(mut self, is_swipeable: bool) -> Self {
        self.swipeable = Some(is_swipeable);
        self
    }

    /// Set explicit gesture thresholds and direction overrides.
    pub fn swipe(mut self, options: EdgeSwipeConfig) -> Self {
        self.options = options;
        self
    }

    /// Choose horizontal or adaptive layout.
    pub fn adaptation(mut self, adaptation: TabBarAdaptation) -> Self {
        self.adaptation = adaptation;
        self
    }

    /// Show an accessory above the bottom bar. Its children can read [`try_use_tab_bar`].
    pub fn tab_view_bottom_accessory(mut self, view: impl View + 'static) -> Self {
        self.bottom = true;
        self.accessory = Some(AnyView::new(view));
        self
    }

    /// Hide the horizontal strip and accessory while a software keyboard is visible.
    pub fn tab_bar_hide_on_keyboard(mut self, hide: bool) -> Self {
        self.hide_on_keyboard = hide;
        self
    }

    /// Default policy for screens without an explicit scroll response.
    pub fn tab_bar_minimize_behavior(mut self, behavior: TabBarMinimizeBehavior) -> Self {
        self.behavior = behavior;
        self
    }
}

impl<T: Copy + Ord + 'static, R: Routable> View for TopTabNavigator<T, R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(tabs) = try_use_tab_navigator::<T, R>() else {
            return;
        };
        let Some(scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        in_scope(scope, || {
            let active = tabs.active_tab_index_signal();
            let (Ok(count), Ok(initial)) = (
                tabs.state.try_with_untracked(|s| s.borrow().tab_count()),
                active.try_peek(),
            ) else {
                return;
            };
            let motion = Motion::new(count, initial as usize, self.options, false);
            let viewport = LocalSignal::new(0.);
            let width = LocalSignal::new(0.);
            let sidebar = Memo::new(move || self.adaptation.is_sidebar(viewport.get()));
            let scroll = LocalSignal::new(TabBarScroll::default());
            let chrome = use_active_screen_chrome::<R>();
            let has_accessory = self.accessory.is_some();
            let bottom = self.bottom;
            let accessory = Memo::new(move || {
                let (hide, behavior) =
                    chrome.with(|c| (c.tab_bar_hide_on_keyboard, c.tab_bar_minimize_behavior));
                let keyboard = use_trait::<KeyboardInsets>();
                let hidden = sidebar.get()
                    || (hide || self.hide_on_keyboard)
                        && (keyboard.visible()
                            || (keyboard.height.is_finite() && keyboard.height > 0.));
                let behavior = if behavior == TabBarMinimizeBehavior::Automatic {
                    self.behavior
                } else {
                    behavior
                };
                let behavior = if !bottom
                    || sidebar.get()
                    || (!has_accessory && behavior == TabBarMinimizeBehavior::Automatic)
                {
                    TabBarMinimizeBehavior::Never
                } else {
                    behavior
                };
                scroll.with(|s| s.accessory(behavior, hidden))
            });
            let bar = TabBarController {
                active,
                motion,
                count,
                scope: scope.index(),
                bottom,
                sidebar,
                accessory,
                scroll,
                width,
            };
            provide_context(bar);
            Pager::install(tabs, bar);
            let is_swipeable = self.swipeable.unwrap_or(!bottom);
            let can_swipe = Memo::new(move || {
                if !is_swipeable || count < 2 || sidebar.get() {
                    return false;
                }
                let _ = tabs.nav.rev.get();
                let w = width.get();
                tabs.state
                    .try_with_untracked(|state| {
                        state.try_borrow().is_ok_and(|s| {
                            !s.has_modal()
                                && match crate::RoutePresentation::of(s.current_route()) {
                                    crate::RoutePresentation::Sheet
                                    | crate::RoutePresentation::Drawer => false,
                                    crate::RoutePresentation::Split => {
                                        w < crate::view_ui::retention::SPLIT_BREAKPOINT_PX
                                    }
                                    crate::RoutePresentation::Push
                                    | crate::RoutePresentation::CardStack { .. } => true,
                                }
                        })
                    })
                    .unwrap_or(false)
            });
            let previous = std::cell::Cell::new(initial);
            create_effect(move || {
                let next = active.get();
                let last = previous.replace(next);
                if !can_swipe.get() {
                    motion.reset(next as usize);
                } else if next != last {
                    if (nativeview_reactive::untrack(|| motion.position()) - next as f32).abs()
                        <= 1.
                    {
                        motion.settle(next as usize);
                    } else {
                        motion.reset(next as usize);
                    }
                }
                if next != last {
                    let _ = scroll.try_set(TabBarScroll::default());
                }
            });
            let panel = Node::new()
                .test_id("nv-tab-panel")
                .debug_id(bar.panel_id())
                .aria(
                    AriaProps::new()
                        .role(AriaRole::TabPanel)
                        .labelled_by(move || bar.tab_id(active.get() as usize)),
                )
                .style(
                    TypedStyle::new()
                        .flex(1.)
                        .min_width_px(0.)
                        .min_height_px(0.)
                        .overflow(Overflow::Hidden),
                );
            let pager = Node::new()
                .test_id("nv-tab-pager")
                .style(move || {
                    TypedStyle::new()
                        .touch_action(Motion::touch_action(can_swipe.get()))
                        .width_pct(100.)
                        .height_pct(100.)
                        .overflow(Overflow::Hidden)
                })
                .on_layout(move |cx| {
                    let w = cx.event().width();
                    if let Ok(index) = active.try_peek()
                        && super::measure(width, if w.is_finite() { w.max(0.) } else { 0. })
                    {
                        motion.reset(index as usize);
                    }
                })
                .child(Outlet::new());
            let drawer = super::try_use_drawer();
            let pager = motion.bind(
                pager,
                move |x| {
                    let reserved = drawer.and_then(|d| d.activation_span(x)).is_some();
                    if reserved || !can_swipe.try_read().unwrap_or(false) {
                        return None;
                    }
                    width.try_with_untracked(|&w| w).ok()
                },
                move |index| {
                    let Ok(before) = active.try_peek() else {
                        return index;
                    };
                    if index != before as usize
                        && can_swipe.try_read().unwrap_or(false)
                        && tabs.state.is_alive()
                    {
                        let _ = tabs.switch_tab_by_index(index);
                    }
                    active.try_peek().unwrap_or(before) as usize
                },
                false,
            );
            let strip = bar::strip(tabs, bar, self.accessory, self.labels, self.icon);
            let root = Node::new()
                .test_id("nv-tabs")
                .style(move || {
                    let style = TypedStyle::new()
                        .display(Display::Flex)
                        .width_pct(100.)
                        .height_pct(100.);
                    // The bar and the pages follow it, whatever the app around them says.
                    let style = if motion.rtl() { style.rtl() } else { style.ltr() };
                    if sidebar.get() {
                        style.flex_row()
                    } else if bottom {
                        style.flex_col_reverse()
                    } else {
                        style.flex_col()
                    }
                })
                .on_layout(move |cx| {
                    let w = cx.event().width();
                    super::measure(viewport, if w.is_finite() { w.max(0.) } else { 0. });
                })
                .child(strip)
                .child(panel.child(beside(move || bar.edges(), pager)));
            (root, ModalHost::new()).mount(cx, target);
        });
    }
}
