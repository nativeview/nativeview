//! Adaptive 3-column [`NavigationSplitView`] (`sidebar` + `content` + `detail`) plus optional
//! trailing `.inspector` column, clamped interactive resize handles, phone-stack collapse, tablet
//! slide-over sidebar drawer, RTL mirroring, ARIA landmarks, and Back-bubbling integration.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_interop::traits::{use_trait, Locale};
use nativeview_reactive::{
    create_child_scope, create_effect_in_scope, current_scope_id, in_scope,
    provide_context_in_scope, Signal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, Overflow, Visibility};
use nativeview_view::{AnyView, AriaProps, ChildTarget, MountCx, Node, View};

use crate::view_ui::insets::beside;
use crate::view_ui::nav::{BubbleOutcome, NavigatorKind, NavigatorNode};

use super::controller::SplitViewController;
use super::geometry::{
    SplitBreakpoints, SplitColumn, SplitColumnVisibility, SplitColumnWidths, SplitLayoutStyle, SplitSizeClass,
};

/// Divider drag handle hit-target width in logical pixels (dp).
const RESIZE_HANDLE_WIDTH_DP: f32 = 6.0;

/// Adaptive 2-column or 3-column split-view workspace (`sidebar` + optional `content` + `detail`)
/// with an optional trailing `.inspector` column, clamped interactive column dividers, phone-stack
/// collapse, and tablet slide-over sidebar drawer.
pub struct NavigationSplitView {
    sidebar: AnyView,
    content: Option<AnyView>,
    detail: AnyView,
    inspector: Option<AnyView>,
    inspector_open: bool,
    visibility: SplitColumnVisibility,
    style: SplitLayoutStyle,
    widths: SplitColumnWidths,
    breakpoints: SplitBreakpoints,
    rtl_override: bool,
    test_id: Option<String>,
}

impl NavigationSplitView {
    /// Creates a 2-column split view (`sidebar` + `detail`).
    pub fn new<S: View + 'static, D: View + 'static>(sidebar: S, detail: D) -> Self {
        Self {
            sidebar: AnyView::new(sidebar),
            content: None,
            detail: AnyView::new(detail),
            inspector: None,
            inspector_open: false,
            visibility: SplitColumnVisibility::All,
            style: SplitLayoutStyle::Balanced,
            widths: SplitColumnWidths::default(),
            breakpoints: SplitBreakpoints::default(),
            rtl_override: false,
            test_id: None,
        }
    }

    /// Creates a 3-column split view (`sidebar` + `content` + `detail`).
    pub fn three_column<S: View + 'static, C: View + 'static, D: View + 'static>(
        sidebar: S,
        content: C,
        detail: D,
    ) -> Self {
        let mut this = Self::new(sidebar, detail);
        this.content = Some(AnyView::new(content));
        this
    }

    /// Attaches an optional trailing inspector panel (toggleable via [`SplitViewController`]).
    pub fn inspector<I: View + 'static>(mut self, inspector: I) -> Self {
        self.inspector = Some(AnyView::new(inspector));
        self
    }

    /// Sets whether the trailing inspector starts open (`false` by default).
    #[inline]
    pub const fn inspector_open(mut self, open: bool) -> Self {
        self.inspector_open = open;
        self
    }

    /// Sets initial [`SplitColumnVisibility`].
    #[inline]
    pub const fn visibility(mut self, visibility: SplitColumnVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// Sets initial [`SplitLayoutStyle`].
    #[inline]
    pub const fn style(mut self, style: SplitLayoutStyle) -> Self {
        self.style = style;
        self
    }

    /// Overrides column width constraints.
    #[inline]
    pub const fn widths(mut self, widths: SplitColumnWidths) -> Self {
        self.widths = widths;
        self
    }

    /// Overrides compact and expanded viewport width breakpoints (dp).
    #[inline]
    pub fn breakpoints(mut self, compact_max: f32, expanded_min: f32) -> Self {
        self.breakpoints = SplitBreakpoints::new(compact_max, expanded_min);
        self
    }

    /// Forces RTL column layout (in addition to live `Locale::is_rtl()` tracking).
    #[inline]
    pub const fn rtl(mut self, rtl: bool) -> Self {
        self.rtl_override = rtl;
        self
    }

    /// Attaches a `test_id` to the root split-view container.
    #[inline]
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.test_id = Some(id.into());
        self
    }
}

fn make_resize_handle(
    get_width: impl Fn() -> f32 + 'static,
    set_width: impl Fn(f32) + 'static,
    is_visible: impl Fn() -> bool + 'static,
    is_trailing: bool,
    rtl_sig: Signal<bool>,
    test_id: &'static str,
) -> Node {
    let dragging = Rc::new(Cell::new(None::<(u32, f32, f32)>));
    let d_down = Rc::clone(&dragging);
    let d_move = Rc::clone(&dragging);
    let d_up = Rc::clone(&dragging);
    let d_cancel = Rc::clone(&dragging);
    let is_visible = Rc::new(is_visible);
    let vis_aria = Rc::clone(&is_visible);
    let vis_style = Rc::clone(&is_visible);
    Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().hidden(move || !vis_aria()))
        .style(move || {
            if !vis_style() {
                TypedStyle::new().display(Display::None).pointer_events_none()
            } else {
                TypedStyle::new()
                    .display(Display::Flex)
                    .width_px(RESIZE_HANDLE_WIDTH_DP)
                    .height_pct(100.0)
            }
        })
        .on_pointer(InteractionEvent::PointerDown, move |ev_cx| {
            let ev = ev_cx.event();
            if ev.pointer_button() == 0 && ev.x().is_finite() {
                d_down.set(Some((ev.pointer_id(), ev.x(), get_width())));
                ev_cx.set_pointer_capture(ev_cx.current_target());
            }
        })
        .on_pointer(InteractionEvent::PointerMove, move |ev_cx| {
            let ev = ev_cx.event();
            if let Some((pid, start_x, start_w)) = d_move.get()
                && pid == ev.pointer_id()
                && ev.x().is_finite()
            {
                let mut sign = if is_trailing { -1.0 } else { 1.0 };
                if rtl_sig.try_peek().unwrap_or(false) {
                    sign = -sign;
                }
                set_width(start_w + sign * (ev.x() - start_x));
            }
        })
        .on_pointer(InteractionEvent::PointerUp, move |ev_cx| {
            let ev = ev_cx.event();
            if d_up.get().is_some_and(|(pid, _, _)| pid == ev.pointer_id()) {
                d_up.set(None);
                ev_cx.release_pointer_capture(ev_cx.current_target());
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |ev_cx| {
            let ev = ev_cx.event();
            if d_cancel.get().is_some_and(|(pid, _, _)| pid == ev.pointer_id()) {
                d_cancel.set(None);
                ev_cx.release_pointer_capture(ev_cx.current_target());
            }
        })
}

impl View for NavigationSplitView {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(split_scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        let has_content = self.content.is_some();
        let has_inspector = self.inspector.is_some();
        let rtl_override = self.rtl_override;

        in_scope(split_scope, || {
            let ctrl = SplitViewController::new_in_scope(
                split_scope,
                has_content,
                has_inspector,
                self.widths,
                self.breakpoints,
                self.visibility,
                self.style,
                self.inspector_open,
                rtl_override,
            );
            create_effect_in_scope(split_scope, move || {
                let rtl = rtl_override || use_trait::<Locale>().is_rtl();
                let _ = ctrl.rtl.try_set(rtl);
            });
            provide_context_in_scope(split_scope, ctrl);
            let _ = NavigatorNode::register_in_scope(
                split_scope,
                NavigatorKind::Split,
                move || ctrl.can_handle_back(),
                move || ctrl.handle_back(),
                |_| BubbleOutcome::PassThrough,
            );

            let taken = |column: SplitColumn| move || ctrl.geometry().taken(column);
            let sidebar_node = Node::new()
                .test_id("nv-split-sidebar")
                .aria(AriaProps::new().role(AriaRole::Navigation).hidden(move || {
                    let g = ctrl.geometry();
                    g.sidebar_width <= 0.0 && !g.sidebar_is_overlay
                }))
                .style(move || {
                    let g = ctrl.geometry();
                    if g.sidebar_is_overlay {
                        let s = TypedStyle::new()
                            .display(Display::Flex)
                            .position_absolute()
                            .inset_top_px(0.0)
                            .inset_bottom_px(0.0)
                            .width_px(g.sidebar_overlay_width)
                            .z_index(20)
                            .visibility(Visibility::Visible);
                        if g.rtl { s.inset_right_px(0.0) } else { s.inset_left_px(0.0) }
                    } else if g.sidebar_width > 0.0 {
                        TypedStyle::new()
                            .display(Display::Flex)
                            .width_px(g.sidebar_width)
                            .height_pct(100.0)
                            .visibility(Visibility::Visible)
                    } else {
                        TypedStyle::new().display(Display::None).pointer_events_none()
                    }
                })
                .child(beside(taken(SplitColumn::Sidebar), self.sidebar));

            let sidebar_handle = make_resize_handle(
                move || ctrl.sidebar_width.peek(),
                move |w| ctrl.set_sidebar_width(w),
                move || {
                    let g = ctrl.geometry();
                    g.size_class != SplitSizeClass::Compact && g.sidebar_width > 0.0
                },
                false,
                ctrl.rtl,
                "nv-split-sidebar-handle",
            );

            let detail_node = Node::new()
                .test_id("nv-split-detail")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Main)
                        .hidden(move || ctrl.geometry().detail_width <= 0.0),
                )
                .style(move || {
                    let g = ctrl.geometry();
                    if g.detail_width > 0.0 {
                        let visible_handles = usize::from(
                            g.size_class != SplitSizeClass::Compact && g.sidebar_width > 0.0,
                        ) + usize::from(
                            g.size_class != SplitSizeClass::Compact && g.content_width > 0.0,
                        ) + usize::from(
                            g.size_class == SplitSizeClass::Expanded && g.inspector_width > 0.0,
                        );
                        let adjusted = (g.detail_width
                            - (visible_handles as f32) * RESIZE_HANDLE_WIDTH_DP)
                            .max(0.0);
                        TypedStyle::new()
                            .display(Display::Flex)
                            .width_px(adjusted)
                            .min_width_px(0.0)
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .height_pct(100.0)
                            .visibility(Visibility::Visible)
                    } else {
                        TypedStyle::new().display(Display::None).pointer_events_none()
                    }
                })
                .child(beside(taken(SplitColumn::Detail), self.detail));

            let overlay_scrim = Node::new()
                .test_id("nv-split-scrim")
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let g = ctrl.geometry();
                    if g.sidebar_is_overlay || g.inspector_is_overlay {
                        TypedStyle::new()
                            .display(Display::Flex)
                            .position_absolute()
                            .inset_top_px(0.0)
                            .inset_right_px(0.0)
                            .inset_bottom_px(0.0)
                            .inset_left_px(0.0)
                            .z_index(10)
                            .background(ColorRgba::rgba(0, 0, 0, 72))
                    } else {
                        TypedStyle::new().display(Display::None).pointer_events_none()
                    }
                })
                .on_press(move |_| {
                    let Some(g) = ctrl.geometry_untracked() else {
                        return;
                    };
                    if g.sidebar_is_overlay {
                        let _ = ctrl.sidebar_overlay_open.try_set(false);
                    } else if g.inspector_is_overlay {
                        let _ = ctrl.inspector_open.try_set(false);
                    }
                });

            let mut root = Node::new()
                .style(move || {
                    let style = TypedStyle::new();
                    // The columns and what is in them follow it, whatever the app around them says.
                    let style = if ctrl.rtl.get() { style.rtl() } else { style.ltr() };
                    style
                        .display(Display::Flex)
                        .flex_row()
                        .position_relative()
                        .overflow(Overflow::Hidden)
                        .width_pct(100.0)
                        .height_pct(100.0)
                })
                .on_layout(move |ev_cx| {
                    ctrl.set_viewport_width(ev_cx.event().width());
                })
                .child(sidebar_node)
                .child(sidebar_handle);

            if let Some(content_view) = self.content {
                let content_node = Node::new()
                    .test_id("nv-split-content")
                    .aria(AriaProps::new().hidden(move || ctrl.geometry().content_width <= 0.0))
                    .style(move || {
                        let g = ctrl.geometry();
                        if g.content_width > 0.0 {
                            TypedStyle::new()
                                .display(Display::Flex)
                                .width_px(g.content_width)
                                .height_pct(100.0)
                                .visibility(Visibility::Visible)
                        } else {
                            TypedStyle::new().display(Display::None).pointer_events_none()
                        }
                    })
                    .child(beside(taken(SplitColumn::Content), content_view));
                let content_handle = make_resize_handle(
                    move || ctrl.content_width.peek(),
                    move |w| ctrl.set_content_width(w),
                    move || {
                        let g = ctrl.geometry();
                        g.size_class != SplitSizeClass::Compact && g.content_width > 0.0
                    },
                    false,
                    ctrl.rtl,
                    "nv-split-content-handle",
                );
                root = root.child(content_node).child(content_handle);
            }

            root = root.child(detail_node);

            if let Some(inspector_view) = self.inspector {
                let inspector_handle = make_resize_handle(
                    move || ctrl.inspector_width.peek(),
                    move |w| ctrl.set_inspector_width(w),
                    move || {
                        let g = ctrl.geometry();
                        g.size_class == SplitSizeClass::Expanded && g.inspector_width > 0.0
                    },
                    true,
                    ctrl.rtl,
                    "nv-split-inspector-handle",
                );
                let inspector_node = Node::new()
                    .test_id("nv-split-inspector")
                    .aria(AriaProps::new().role(AriaRole::Complementary).hidden(move || {
                        let g = ctrl.geometry();
                        g.inspector_width <= 0.0 && !g.inspector_is_overlay
                    }))
                    .style(move || {
                        let g = ctrl.geometry();
                        if g.inspector_is_overlay {
                            let s = TypedStyle::new()
                                .display(Display::Flex)
                                .position_absolute()
                                .inset_top_px(0.0)
                                .inset_bottom_px(0.0)
                                .width_px(g.inspector_overlay_width)
                                .z_index(20)
                                .visibility(Visibility::Visible);
                            if g.rtl { s.inset_left_px(0.0) } else { s.inset_right_px(0.0) }
                        } else if g.inspector_width > 0.0 {
                            TypedStyle::new()
                                .display(Display::Flex)
                                .width_px(g.inspector_width)
                                .height_pct(100.0)
                                .visibility(Visibility::Visible)
                        } else {
                            TypedStyle::new().display(Display::None).pointer_events_none()
                        }
                    })
                    .child(beside(taken(SplitColumn::Inspector), inspector_view));
                root = root.child(inspector_handle).child(inspector_node);
            }

            root = root.child(overlay_scrim);
            if let Some(tid) = self.test_id {
                root = root.test_id(tid);
            }
            root.mount(cx, target);
        });
    }
}
