//! A docked or interactive navigation panel with one guarded dismissal path.

use nativeview_reactive::{
    LocalSignal, Memo, ScopeId, Signal, create_child_scope, create_effect, current_scope_id, in_scope,
    provide_context, try_use_context,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, Overflow};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    AnyView, AriaProps, ChildTarget, MountCx, Node, SafeArea, SafeAreaEdges, View, use_theme_values,
};
use std::borrow::Cow;

use super::{DrawerConfig, DrawerEdge, DrawerGeometry, DrawerType, FocusOrigin, Motion, focus_when};
use crate::view_ui::insets::{beside, side};
use crate::view_ui::nav::{BubbleOutcome, LeaveGuards, NavigatorKind, NavigatorNode};
use crate::view_ui::retention::underlay_scrim;

/// A scoped handle to the nearest drawer. After unmount, requests are harmless no-ops.
#[derive(Clone, Copy)]
pub struct DrawerController {
    open: Signal<bool>,
    geometry: Memo<DrawerGeometry>,
    docked: Memo<bool>,
    bounds: LocalSignal<(f32, f32)>,
    edge_width: f32,
    motion: Motion,
    guards: LocalSignal<LeaveGuards>,
    pub(super) origin: FocusOrigin,
}

impl DrawerController {
    /// Physical panel and scrim coordinates, or `None` after disposal.
    pub fn geometry(self) -> Option<DrawerGeometry> {
        self.geometry.try_read().ok()
    }

    /// The panel is always visible in permanent mode.
    pub fn is_permanent(self) -> bool {
        self.docked.try_read().unwrap_or(false)
    }

    /// The committed state, independent of in-flight animation.
    pub fn is_open(self) -> bool {
        self.is_permanent() || self.can_handle_back()
    }

    /// Only an open overlay consumes a Back command.
    pub fn can_handle_back(self) -> bool {
        self.open.try_read().unwrap_or(false) && !self.is_permanent()
    }

    /// Live reveal fraction.
    pub fn progress(self) -> f32 {
        if self.is_permanent() {
            1.
        } else {
            self.motion.progress()
        }
    }

    // A nested pager yields the activation band to the enclosing drawer.
    pub(super) fn activation_span(self, x: f32) -> Option<f32> {
        let g = self.geometry()?;
        if self.is_permanent() || g.width <= 0. {
            return None;
        }
        let (left, width) = self.bounds.try_with_untracked(|&v| v).ok()?;
        let local = x - left;
        let edge = if g.right { width - local } else { local };
        let allowed = self.can_handle_back()
            || self.progress() > 0.
            || (edge >= 0. && edge <= self.edge_width && edge <= width);
        allowed.then_some(g.width)
    }

    /// Open an overlay. Returns false if already open, docked or disposed.
    pub fn open(self) -> bool {
        if self.is_open() || self.open.try_set(true).is_err() {
            return false;
        }
        self.motion.settle(1);
        true
    }

    /// Dismiss through panel leave guards. Returns false if held or already closed.
    pub fn close(self) -> bool {
        self.dismiss(Vec::new()) == BubbleOutcome::Handled
    }

    /// Toggle an overlay without bypassing pending edits.
    pub fn toggle(self) -> bool {
        if self.is_open() {
            self.close()
        } else {
            self.open()
        }
    }

    fn dismiss(self, mut agreed: Vec<u64>) -> BubbleOutcome {
        if !self.can_handle_back() {
            return BubbleOutcome::PassThrough;
        }
        let Ok(guards) = self.guards.try_with_untracked(Clone::clone) else {
            return BubbleOutcome::PassThrough;
        };
        let again: std::rc::Rc<dyn Fn(Vec<u64>) -> bool> =
            std::rc::Rc::new(move |ids| self.dismiss(ids) == BubbleOutcome::Handled);
        if !guards.agree_to_dismiss(&mut agreed, &again) {
            self.motion.settle(1);
            return BubbleOutcome::Held;
        }
        guards.invalidate();
        if self.open.try_set(false).is_err() {
            return BubbleOutcome::PassThrough;
        }
        self.motion.settle(0);
        BubbleOutcome::Handled
    }
}

/// Look up the drawer surrounding this panel or content.
pub fn try_use_drawer() -> Option<DrawerController> {
    try_use_context()
}

/// A drawer and its main content. Build panel actions inside `LazyChildren` to access
/// [`try_use_drawer`]. Guards installed in the panel can defer any dismissal.
pub struct DrawerNavigator {
    config: DrawerConfig,
    panel: AnyView,
    label: Cow<'static, str>,
    content: AnyView,
}

impl DrawerNavigator {
    /// The first child is the side panel, the second is the main content.
    pub fn new(panel: impl View + 'static, content: impl View + 'static) -> Self {
        Self {
            config: DrawerConfig::default(),
            panel: AnyView::new(panel),
            label: Cow::Borrowed("Navigation"),
            content: AnyView::new(content),
        }
    }

    /// Localized name for the drawer dialog or sidebar landmark.
    pub fn aria_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.label = label.into();
        self
    }

    /// Supply the complete layout and gesture policy.
    pub fn config(mut self, config: DrawerConfig) -> Self {
        self.config = config;
        self
    }

    /// Choose which surface moves.
    pub fn drawer_type(mut self, kind: DrawerType) -> Self {
        self.config.drawer_type = kind;
        self
    }

    /// Choose the logical activation edge.
    pub fn edge(mut self, edge: DrawerEdge) -> Self {
        self.config.edge = edge;
        self
    }

    /// Set the preferred width before clamping to the viewport.
    pub fn drawer_width_px(mut self, width: f32) -> Self {
        self.config.drawer_width_px = width;
        self
    }

    /// Dock the panel at and above this width.
    pub fn permanent_breakpoint_px(mut self, width: f32) -> Self {
        self.config.permanent_breakpoint_px = Some(width);
        self
    }

    /// Mirror layout and input independent of the ambient locale.
    pub fn rtl(mut self, rtl: bool) -> Self {
        self.config.swipe.rtl = rtl;
        self
    }

    /// Snap programmatic and release transitions.
    pub fn reduced_motion(mut self, reduced: bool) -> Self {
        self.config.swipe.reduced_motion = reduced;
        self
    }
}

struct Panel {
    scope: ScopeId,
    guards: LeaveGuards,
    geometry: Memo<DrawerGeometry>,
    view: AnyView,
}

impl View for Panel {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        in_scope(self.scope, || {
            provide_context(self.guards);
            let geometry = self.geometry;
            SafeArea::new()
                // The page is at its other side.
                .edges(move || SafeAreaEdges::ALL.without(side(geometry.with(|at| at.right))))
                .nv_style(TypedStyle::new().flex(1.))
                .child(self.view)
                .mount(cx, target);
        });
    }
}

impl View for DrawerNavigator {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        in_scope(scope, || {
            let config = self.config;
            let bounds = LocalSignal::new((0_f32, 0_f32));
            let open = Signal::new(false);
            // Positive motion opens a left drawer, and advances a right-to-left pager.
            let leading = config.edge == DrawerEdge::Leading;
            let motion = Motion::new(2, 0, config.swipe, leading);
            let geometry = Memo::new(move || {
                config.geometry(bounds.get().1, motion.progress(), motion.rtl() ^ leading)
            });
            let guards = LeaveGuards::new_in_scope(scope);
            let docked = Memo::new(move || geometry.get().kind == DrawerType::Permanent);
            let drawer = DrawerController {
                open,
                bounds,
                docked,
                edge_width: config.swipe.edge_width,
                geometry,
                motion,
                guards: LocalSignal::new(guards.clone()),
                origin: FocusOrigin::new(),
            };
            provide_context(drawer);
            NavigatorNode::register_in_scope(
                scope,
                NavigatorKind::Drawer,
                move || drawer.can_handle_back(),
                move || drawer.dismiss(Vec::new()),
                |_| BubbleOutcome::PassThrough,
            );
            let panel_guards = guards.clone();
            create_effect(move || {
                let permanent = docked.get();
                panel_guards.invalidate();
                let _ = open.try_set(false);
                motion.reset(usize::from(permanent));
            });
            let overlay = move || drawer.can_handle_back();
            let visible = move || drawer.is_open() || drawer.progress() > 0.;
            let root = Node::new()
                .test_id("nv-drawer")
                .style(move || {
                    let style = TypedStyle::new();
                    // The panel and the page follow it, whatever the app around them says.
                    let style = if motion.rtl() ^ leading { style.rtl() } else { style.ltr() };
                    style
                        .touch_action(Motion::touch_action(!docked.get()))
                        .position_relative()
                        .overflow(Overflow::Hidden)
                        .width_pct(100.)
                        .height_pct(100.)
                })
                .on_layout(move |cx| {
                    let e = cx.event();
                    let rect = if e.x().is_finite() && e.width().is_finite() && e.width() > 0. {
                        (e.x(), e.width())
                    } else {
                        (0., 0.)
                    };
                    if super::measure(bounds, rect) {
                        motion.reset(usize::from(drawer.is_open()));
                    }
                });
            let Some(panel_scope) = create_child_scope(scope) else { return };
            let close_keys = super::BackLayers::for_surface(cx).listener(drawer, panel_scope);
            let root = motion.bind(
                root,
                move |x| drawer.activation_span(x),
                move |next| {
                    if next == 1 {
                        drawer.open();
                    } else {
                        drawer.close();
                    }
                    usize::from(drawer.is_open())
                },
                true,
            );
            let main = Node::new()
                .test_id("nv-drawer-content")
                .inert(overlay)
                .aria(AriaProps::new().hidden(overlay))
                .style(move || {
                    let g = geometry.get();
                    let style = TypedStyle::new().z_index(1).height_pct(100.);
                    if docked.get() {
                        // The room for the panel is on its own side, from wherever the page is laid out.
                        let style = style.width_px(g.content_width);
                        if g.right { style.margin_right(g.width) } else { style.margin_left(g.width) }
                    } else {
                        style
                            .width_pct(100.)
                            .transform(Transform2D::translate(g.content_x, 0.))
                    }
                });
            let main = super::DrawerContent {
                shell: main,
                content: AnyView::new(beside(
                    move || if docked.get() { side(!geometry.with(|at| at.right)) } else { SafeAreaEdges::NONE },
                    self.content,
                )),
                drawer,
            };
            let panel = Node::new()
                .test_id("nv-drawer-panel")
                .aria(
                    AriaProps::new()
                        .role(move || {
                            if docked.get() {
                                AriaRole::Complementary
                            } else {
                                AriaRole::Dialog
                            }
                        })
                        .label(self.label.into_owned())
                        .modal(overlay)
                        .hidden(move || !drawer.is_open()),
                )
                .inert(move || !drawer.is_open())
                .with(focus_when(overlay))
                .style(move || {
                    if !visible() {
                        return TypedStyle::new().display(Display::None);
                    }
                    let g = geometry.get();
                    let style = TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.)
                        .inset_bottom_px(0.)
                        .width_px(g.width)
                        .background(use_theme_values().color(nativeview_abi::SemanticColor::Card))
                        .z_index(if g.kind == DrawerType::Back { 0 } else { 3 });
                    // Layout events report the untransformed origin. Anchor the
                    // panel where its children take input and move only the
                    // remaining distance while the drawer is in flight.
                    let (style, anchor) = if g.right {
                        (style.inset_right_px(0.), bounds.get().1 - g.width)
                    } else {
                        (style.inset_left_px(0.), 0.)
                    };
                    let offset = g.panel_x - anchor;
                    if offset == 0. {
                        style
                    } else {
                        style.transform(Transform2D::translate(offset, 0.))
                    }
                })
                .child(Panel {
                    scope: panel_scope,
                    guards,
                    geometry,
                    view: self.panel,
                });
            let scrim = Node::new()
                .test_id("nv-drawer-scrim")
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let g = geometry.get();
                    let style = underlay_scrim(g.scrim_alpha, overlay()).z_index(2);
                    if g.kind == DrawerType::Back || g.kind == DrawerType::Slide {
                        style.transform(Transform2D::translate(g.content_x, 0.))
                    } else {
                        style
                    }
                })
                .on_press(move |_| {
                    drawer.close();
                });
            root.child(main)
                .child(scrim)
                .child(panel)
                .child(close_keys)
                .mount(cx, target);
        });
    }
}
