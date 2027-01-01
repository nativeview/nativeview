//! Descriptor, visible-pane renderer, and reactive context for [`super::SlidingPanes`].

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_interop::traits::{ContainerSize, ReducedMotion, use_trait};
use nativeview_reactive::{Callback, CopyProp, Memo, ReadSignal, try_use_context, untrack};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaCurrent, AriaRole, Interaction, Overflow, ScrollSnapAlign};
use nativeview_view::{AnyView, AriaProps, KeyedRemount, Node, OptTextProp};

use crate::theme::use_theme;

use super::layout::{DEFAULT_ACTIVE_MIN_WIDTH_PX, DEFAULT_PANE_WIDTH_PX, SpineAccent};

/// Descriptor for one pane inside [`super::SlidingPanes`].
#[derive(Clone)]
pub struct SlidingPaneItem {
    /// Stable unique identifier used for keyed reconciliation and retained scroll/signal state.
    pub id: Cow<'static, str>,
    /// Short title displayed vertically on the collapsed spine and exposed as the pane's ARIA label.
    pub title: Cow<'static, str>,
    /// Optional short category/kicker displayed at the top of the collapsed spine.
    pub kicker: Option<Cow<'static, str>>,
    /// Optional accessible status label paired with `accent.status_color`.
    pub status_label: Option<Cow<'static, str>>,
    /// Optional destination URL attached to the collapsed spine via `nv.link` for zero-JS SSR.
    pub href: Option<Cow<'static, str>>,
    /// Optional per-pane width override in dp when rendered as a reference (non-active) pane.
    pub width_px: Option<f32>,
    /// Optional visual accent strip and status indicator dot on the collapsed spine.
    pub accent: SpineAccent,
    /// Optional explicit test ID for this pane container.
    pub test_id: Option<Cow<'static, str>>,
    /// Pane content factory receiving `is_active: bool` (`false` when shown as a reference pane).
    ///
    /// A pane is as high as the stack and cuts off what does not fit: content that can be higher, also with a larger
    /// text size, brings its own [`crate::ScrollArea`].
    pub render: Rc<dyn Fn(bool) -> AnyView>,
}

impl SlidingPaneItem {
    /// Creates a new [`SlidingPaneItem`] with stable `id`, accessible `title`, and `render` closure.
    pub fn new(
        id: impl Into<Cow<'static, str>>,
        title: impl Into<Cow<'static, str>>,
        render: impl Fn(bool) -> AnyView + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            kicker: None,
            status_label: None,
            href: None,
            width_px: None,
            accent: SpineAccent::NONE,
            test_id: None,
            render: Rc::new(render),
        }
    }

    /// Sets the optional short kicker displayed at the top of the collapsed spine.
    #[must_use]
    pub fn with_kicker(mut self, kicker: impl Into<Cow<'static, str>>) -> Self {
        self.kicker = Some(kicker.into());
        self
    }

    /// Sets the optional accessible status text paired with the spine's status indicator.
    #[must_use]
    pub fn with_status_label(mut self, status: impl Into<Cow<'static, str>>) -> Self {
        self.status_label = Some(status.into());
        self
    }

    /// Sets the optional destination URL rendered on the collapsed spine for zero-JS SSR `<a href>`.
    #[must_use]
    pub fn with_href(mut self, href: impl Into<Cow<'static, str>>) -> Self {
        self.href = Some(href.into());
        self
    }

    /// Sets a custom fixed width in dp for this pane when shown as a reference pane.
    #[must_use]
    pub fn with_width_px(mut self, width_px: f32) -> Self {
        self.width_px = Some(width_px);
        self
    }

    /// Sets the spine accent strip and/or status dot colors.
    #[must_use]
    pub fn with_accent(mut self, accent: SpineAccent) -> Self {
        self.accent = accent;
        self
    }

    /// Sets an explicit test ID on this pane container.
    #[must_use]
    pub fn with_test_id(mut self, test_id: impl Into<Cow<'static, str>>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }
}

/// Reactive context provided by [`super::SlidingPanes`] so descendants can inspect and switch the
/// active pane without prop drilling.
#[derive(Clone, Copy)]
pub struct SlidingPaneContext {
    pub(crate) active: Memo<usize>,
    pub(crate) count: Memo<usize>,
    pub(crate) select_cb: Callback<usize>,
}

impl SlidingPaneContext {
    /// Creates a new [`SlidingPaneContext`].
    #[inline]
    pub fn new(active: Memo<usize>, count: Memo<usize>, select_cb: Callback<usize>) -> Self {
        Self {
            active,
            count,
            select_cb,
        }
    }

    /// Currently active pane index (`0`-based).
    #[inline]
    pub fn active_index(self) -> usize {
        self.active.get()
    }

    /// Total number of panes in the stack.
    #[inline]
    pub fn pane_count(self) -> usize {
        self.count.get()
    }

    /// Requests focusing/activating `index` (clamped to `0..pane_count`).
    #[inline]
    pub fn select(self, index: usize) {
        let len = untrack(|| self.count.get());
        if len > 0 {
            let _ = self.select_cb.try_call(index.min(len - 1));
        }
    }

    /// Moves focus to the previous pane in the stack (no-op at `0`).
    #[inline]
    pub fn focus_prev(self) {
        let cur = untrack(|| self.active.get());
        if cur > 0 {
            self.select(cur - 1);
        }
    }

    /// Moves focus to the next pane in the stack (no-op at `pane_count - 1`).
    #[inline]
    pub fn focus_next(self) {
        let (cur, len) = untrack(|| (self.active.get(), self.count.get()));
        if cur + 1 < len {
            self.select(cur + 1);
        }
    }
}

/// Returns the nearest enclosing [`SlidingPaneContext`], if rendered inside [`super::SlidingPanes`].
#[inline]
pub fn use_sliding_panes() -> Option<SlidingPaneContext> {
    try_use_context::<SlidingPaneContext>()
}

/// Row model for one side-by-side visible pane slot.
#[derive(Clone)]
pub struct VisiblePaneRow {
    /// Pane item descriptor.
    pub item: SlidingPaneItem,
    /// Original index inside the `panes` vector.
    pub index: usize,
    /// Whether this pane is currently active.
    pub is_active: bool,
    /// Whether this is the only pane in the stack.
    pub is_solo: bool,
    /// Whether this pane is the last visible pane in the viewport.
    pub is_last_visible: bool,
}

/// Filters an optional dimension to strictly positive finite pixels.
#[inline]
pub fn valid_positive(opt: Option<f32>) -> Option<f32> {
    opt.filter(|&v| v.is_finite() && v > 0.0)
}

/// Resolves live container width from explicit override, measured layout rect, or `ContainerSize`.
#[inline]
pub fn resolve_container_width(
    explicit: Option<f32>,
    measured: Option<nativeview_engine::LayoutRect>,
) -> f32 {
    if let Some(w) = valid_positive(explicit) {
        return w;
    }
    if let Some(r) = measured
        && r.width.is_finite()
        && r.width > 0.0
    {
        return r.width;
    }
    let cs = use_trait::<ContainerSize>();
    if cs.width.is_finite() && cs.width > 0.0 {
        cs.width
    } else {
        0.0
    }
}

/// Returns `true` when `target` or an ancestor up to `boundary` captures printable text keys.
pub fn target_captures_text_keys(store: &NodeStore, mut target: NodeId, boundary: NodeId) -> bool {
    for _ in 0..MAX_TREE_DEPTH {
        if !store.is_live(target) {
            return false;
        }
        if store
            .try_row::<Interaction>(target)
            .is_some_and(|i| i.captures_text_keys())
        {
            return true;
        }
        if target == boundary {
            return false;
        }
        match store.parent(target) {
            Some(p) if p != target => target = p,
            _ => return false,
        }
    }
    false
}

/// Builds one visible pane container with ARIA region semantics, fixed/active sizing, and snap.
#[allow(clippy::too_many_arguments)]
pub fn build_visible_pane_node(
    sig: ReadSignal<VisiblePaneRow>,
    base_id: String,
    snap_copy: CopyProp<bool>,
    solo_max_copy: CopyProp<Option<f32>>,
    active_min_copy: CopyProp<f32>,
    pane_w_copy: CopyProp<f32>,
    pane_widths_copy: CopyProp<Option<HashMap<Cow<'static, str>, f32>>>,
    cw_copy: CopyProp<Option<f32>>,
    measured_rect: ReadSignal<Option<nativeview_engine::LayoutRect>>,
    is_rtl: impl Fn() -> bool + Copy + 'static,
    select_cb: Callback<usize>,
) -> Node {
    let pane_tid = OptTextProp::Derived(Box::new(move || {
        sig.with(|r| {
            Some(
                r.item
                    .test_id
                    .clone()
                    .unwrap_or_else(|| Cow::Owned(format!("{base_id}-pane-{}", r.item.id))),
            )
        })
    }));
    let pane_label = OptTextProp::Derived(Box::new(move || {
        sig.with(|r| Some(r.item.title.clone()))
    }));
    let is_active_memo = Memo::new(move || sig.with(|r| r.is_active));
    let pane_body = KeyedRemount::new(
        move || is_active_memo.get(),
        move |&active| {
            let render = untrack(|| sig.with(|r| Rc::clone(&r.item.render)));
            (render)(active)
        },
    );
    Node::new()
        .test_id(pane_tid)
        .data_slot("sliding-pane")
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(pane_label)
                .current(move || is_active_memo.get().then_some(AriaCurrent::Page)),
        )
        .style(move || {
            let theme = use_theme();
            let reduced = use_trait::<ReducedMotion>();
            let rtl = is_rtl();
            let (is_active, is_solo, is_last, item_w, pane_id) = sig.with(|r| {
                (
                    r.is_active,
                    r.is_solo,
                    r.is_last_visible,
                    r.item.width_px,
                    r.item.id.clone(),
                )
            });
            let external_w = pane_widths_copy
                .with(|opt| opt.as_ref().and_then(|m| m.get(&pane_id).copied()))
                .and_then(|w| valid_positive(Some(w)))
                .or_else(|| valid_positive(item_w));
            let mut s = TypedStyle::col()
                .height_pct(100.0)
                .min_height_px(0.0)
                .overflow(Overflow::Hidden)
                .bg(theme.surface.base);
            if snap_copy.get() {
                s = s.scroll_snap_align(ScrollSnapAlign::Start);
            }
            if is_solo {
                s = s.flex_grow(1.0).flex_shrink(1.0).min_width_px(0.0);
                if let Some(max_w) = external_w.or_else(|| valid_positive(solo_max_copy.get())) {
                    s = s.max_width_px(max_w);
                }
            } else if is_active {
                let cw = resolve_container_width(cw_copy.get(), measured_rect.get());
                if let Some(explicit_w) = external_w {
                    let eff_w = if cw > 0.0 { explicit_w.min(cw) } else { explicit_w };
                    if is_last {
                        s = s.flex_grow(1.0).flex_shrink(1.0).min_width_px(eff_w);
                    } else {
                        s = s
                            .width_px(eff_w)
                            .min_width_px(eff_w)
                            .flex_grow(0.0)
                            .flex_shrink(0.0);
                    }
                } else {
                    let min_w = valid_positive(Some(active_min_copy.get()))
                        .unwrap_or(DEFAULT_ACTIVE_MIN_WIDTH_PX);
                    let eff_min = if cw > 0.0 { min_w.min(cw) } else { min_w };
                    s = s.flex_grow(1.0).flex_shrink(1.0).min_width_px(eff_min);
                }
            } else {
                let ref_w = external_w
                    .or_else(|| valid_positive(Some(pane_w_copy.get())))
                    .unwrap_or(DEFAULT_PANE_WIDTH_PX);
                s = s
                    .width_px(ref_w)
                    .min_width_px(ref_w)
                    .flex_grow(0.0)
                    .flex_shrink(0.0);
            }
            if !is_last || is_solo {
                if rtl {
                    s = s
                        .border_left_width(1.0)
                        .border_left_color(theme.border.subtle);
                } else {
                    s = s
                        .border_right_width(1.0)
                        .border_right_color(theme.border.subtle);
                }
            }
            if !reduced {
                s = s.transition_transform();
            }
            s
        })
        .on_press(move |_| {
            let (idx, active) = untrack(|| sig.with(|r| (r.index, r.is_active)));
            if !active {
                let _ = select_cb.try_call(idx);
            }
        })
        .child(pane_body)
}
