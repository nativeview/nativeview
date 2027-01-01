//! Resizable horizontal and vertical [`SplitPane`] component backed by [`SplitPaneState`]
//! with responsive proportional flex sizing, drift-free pointer-captured dragging,
//! collapse/restore memory, RTL mirroring, 25/50/75 snap points, and keyboard resizing in logical
//! pixels.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_primitives::{
    DEFAULT_SNAP_TOLERANCE_PX, ResizeSteps, SplitDividerOptions, SplitHost, SplitMetrics, SplitPlace, split_divider,
    split_divider_style,
};
use nativeview_reactive::{Callback, LocalSignal, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{Overflow, Visibility};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
    use_node_rect_when, use_node_ref,
};

use crate::components::interactive::{hover_bg, use_instance_id};
pub use crate::components::split_pane_state::{SplitBound, SplitPaneState};
use crate::focus::Orientation;
use crate::parts::use_is_rtl;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// The two panes as their divider sees them.
#[derive(Clone, Copy)]
struct Panes {
    state: LocalSignal<SplitPaneState>,
    held: StoredValue<Option<SplitMetrics>>,
    on_change: Option<Callback<f32>>,
}

impl SplitHost for Panes {
    fn metrics(self) -> Option<SplitMetrics> {
        Some(self.state.with(SplitPaneState::metrics))
    }

    fn put(self, place: SplitPlace) {
        if self.state.with_untracked(|state| state.metrics().place) != place
            && self.state.with_mut(|state| state.put(place))
            && let Some(on_change) = self.on_change
        {
            let _ = on_change.try_call(self.state.with_untracked(SplitPaneState::primary_ratio));
        }
    }

    fn axis(self) -> Orientation {
        self.state.with(SplitPaneState::orientation)
    }

    fn is_rtl(self) -> bool {
        use_is_rtl(None)
    }

    fn held(self) -> Option<SplitMetrics> {
        self.held.get()
    }

    fn hold(self, held: Option<SplitMetrics>) {
        self.held.set(held);
    }
}

#[inline]
fn valid_explicit_size(explicit: Option<f32>) -> Option<f32> {
    explicit.filter(|&v| v.is_finite() && v > 0.0)
}

#[inline]
fn resolve_split_container_size(
    orientation: Orientation,
    explicit: Option<f32>,
    measured: Option<nativeview_engine::LayoutRect>,
) -> f32 {
    if let Some(v) = valid_explicit_size(explicit) {
        return v;
    }
    if let Some(r) = measured {
        let m = if orientation == Orientation::Horizontal {
            r.width
        } else {
            r.height
        };
        if m.is_finite() && m > 0.0 {
            return m;
        }
    }
    let cs = use_trait::<ContainerSize>();
    let live = if orientation == Orientation::Horizontal {
        cs.width
    } else {
        cs.height
    };
    if live.is_finite() && live > 0.0 {
        live
    } else {
        0.0
    }
}

/// Two panes with a divider between them that people move, with the pointer or from the keyboard.
///
/// A released divider snaps to `snap_detents` (25%, 50% and 75% by default) within `snap_tolerance_px` logical pixels
/// (8 by default, whatever the size of the split). Holding Alt/Option while letting go keeps it where it is, and
/// `Escape` puts it back. Dragged below
/// `collapse_threshold_px`, the primary pane collapses, and the same drag can open it again. That is half of its least
/// size by default, and `0` turns it off. With `collapsible` off, the pane never collapses. A double click brings
/// `initial_ratio` back. A single click does nothing.
///
/// The focused divider moves by `keyboard_steps`: 16 logical pixels for an arrow key, 64 with Shift. `Home` and `End` go
/// to the limits, `Enter` or `Space` collapses the primary pane and opens it again, and `Delete` or `Backspace` brings
/// `initial_ratio` back.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SplitPane(
    #[prop(default = Orientation::Horizontal)] orientation: Prop<Orientation>,
    #[prop(default = 0.5)] initial_ratio: f32,
    #[prop(default)] container_size: OptProp<f32>,
    #[prop(default = 6.0)] divider_size: Prop<f32>,
    #[prop(default = SplitBound::Pixels(80.0))] min_primary: Prop<SplitBound>,
    #[prop(default)] max_primary: OptProp<SplitBound>,
    #[prop(default = SplitBound::Pixels(80.0))] min_secondary: Prop<SplitBound>,
    #[prop(default = ResizeSteps::default())] keyboard_steps: Prop<ResizeSteps>,
    #[prop(default = true)] collapsible: Prop<bool>,
    #[prop(default)] collapse_threshold_px: OptProp<f32>,
    #[prop(default = true)] snap_points: Prop<bool>,
    #[prop(default)] snap_detents: OptProp<Vec<f32>>,
    #[prop(default = DEFAULT_SNAP_TOLERANCE_PX)] snap_tolerance_px: Prop<f32>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<f32>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    primary: AnyView,
    secondary: AnyView,
) -> impl View {
    let orientation = orientation.into_copy();
    let container_size = container_size.into_copy();
    let divider_size = divider_size.into_copy();
    let min_primary = min_primary.into_copy();
    let max_primary = max_primary.into_copy();
    let min_secondary = min_secondary.into_copy();
    let collapsible = collapsible.into_copy();
    let collapse_threshold_px = collapse_threshold_px.into_copy();
    let snap_points = snap_points.into_copy();
    let snap_detents = snap_detents.into_copy();
    let options = SplitDividerOptions::new(
        keyboard_steps.into_copy(),
        OptProp::Derived(Box::new(move || if snap_points.get() { snap_detents.get() } else { Some(Vec::new()) })),
        snap_tolerance_px.into_copy(),
    );
    let a11y_copy = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-split-pane", tid_str.as_deref());
    let root_ref = use_node_ref();
    let measured_rect = use_node_rect_when(root_ref, move || {
        valid_explicit_size(container_size.get()).is_none()
    });

    let state = LocalSignal::new(untrack(|| {
        let o = orientation.get();
        let cs = resolve_split_container_size(o, container_size.get(), measured_rect.get());
        let mut s = SplitPaneState::new(o, cs, initial_ratio)
            .with_divider_size(divider_size.get())
            .with_min_primary(min_primary.get())
            .with_min_secondary(min_secondary.get())
            .with_collapsible(collapsible.get());
        if let Some(max_p) = max_primary.get() {
            s = s.with_max_primary(max_p);
        }
        s.set_collapse_threshold_px(collapse_threshold_px.get());
        s
    }));

    create_effect(move || {
        let o = orientation.get();
        let cs = resolve_split_container_size(o, container_size.get(), measured_rect.get());
        let ds = divider_size.get();
        let min_p = min_primary.get();
        let max_p = max_primary.get();
        let min_s = min_secondary.get();
        let col = collapsible.get();
        state.with_mut(|s| {
            s.sync_config(o, cs, ds, min_p, max_p, min_s, col);
        });
    });
    create_effect(move || {
        let threshold = collapse_threshold_px.get();
        state.with_mut(|s| s.set_collapse_threshold_px(threshold));
    });
    let panes = Panes { state, held: StoredValue::new(None), on_change };

    let primary_id = format!("{base_id}-primary");
    let divider_id = format!("{base_id}-divider");
    let secondary_id = format!("{base_id}-secondary");

    let collapsed_data_mod = crate::parts::html_data_attrs_mod(move || {
        let collapsed = state.with(|s| s.is_collapsed());
        vec![(
            "collapsed".to_owned(),
            if collapsed { "true" } else { "false" }.to_owned(),
        )]
    });

    Node::new()
        .test_id(base_id)
        .node_ref(root_ref)
        .with(with)
        .style(move || {
            let is_horiz = orientation.get() == Orientation::Horizontal;
            let explicit_cs = valid_explicit_size(container_size.get());
            let base = if is_horiz {
                let s = TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Stretch)
                    .height_pct(100.0)
                    .min_width_px(0.0);
                match explicit_cs {
                    Some(cs) => s.width_px(cs),
                    None => s.width_pct(100.0),
                }
            } else {
                let s = TypedStyle::new()
                    .flex_col()
                    .width_pct(100.0)
                    .min_height_px(0.0);
                match explicit_cs {
                    Some(cs) => s.height_px(cs),
                    None => s.height_pct(100.0),
                }
            };
            base.merge_opt(nv_style.get().as_ref())
        })
        .child(
            Node::new()
                .test_id(primary_id)
                .with(collapsed_data_mod)
                .style(move || {
                    let is_horiz = orientation.get() == Orientation::Horizontal;
                    let (primary_ratio, is_collapsed) =
                        state.with(|s| (s.primary_ratio(), s.is_collapsed()));
                    if is_collapsed {
                        // Without extent on both axes: text wrapped at zero width is as tall as
                        // its letters and would stretch the split. Hidden, so that no control in
                        // it can take the focus.
                        TypedStyle::new()
                            .width_px(0.0)
                            .height_px(0.0)
                            .min_width_px(0.0)
                            .min_height_px(0.0)
                            .flex_grow(0.0)
                            .flex_shrink(0.0)
                            .overflow_mode(Overflow::Hidden)
                            .visibility(Visibility::Hidden)
                    } else if is_horiz {
                        TypedStyle::new()
                            .flex_basis_px(0.0)
                            .flex_grow(primary_ratio)
                            .flex_shrink(1.0)
                            .min_width_px(0.0)
                            .overflow_mode(Overflow::Hidden)
                    } else {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_basis_px(0.0)
                            .flex_grow(primary_ratio)
                            .flex_shrink(1.0)
                            .min_height_px(0.0)
                            .overflow_mode(Overflow::Hidden)
                    }
                })
                .child(primary),
        )
        .child(
            Node::new()
                .test_id(divider_id)
                .aria(
                    AriaProps::new()
                        .label(OptTextProp::Derived(Box::new(move || {
                            Some(
                                a11y_copy
                                    .get()
                                    .unwrap_or(std::borrow::Cow::Borrowed("Resize split pane")),
                            )
                        }))),
                )
                .with(split_divider(panes, options))
                .style(move || {
                    let theme = use_theme();
                    let is_horiz = orientation.get() == Orientation::Horizontal;
                    let ds = divider_size.get();
                    let divider_base = if is_horiz {
                        TypedStyle::new().width_px(ds).flex_shrink(0.0)
                    } else {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(ds)
                            .flex_shrink(0.0)
                    };
                    let divider_hover = hover_bg(&theme, theme.border.strong);
                    let divider_active = theme.border.focus;
                    split_divider_style(divider_base, orientation.get())
                        .justify_content(FlexJustify::Center)
                        .align_items(FlexAlign::Center)
                        .surface(TypedSurfaceStyle {
                            background: theme.border.default,
                            border_width: 0.0,
                            border_color: theme.border.default,
                            border_radius: 0.0,
                            opacity: 1.0,
                            box_shadow: None,
                        })
                        .on_hover_with(|p| p.bg(divider_hover))
                        .on_active_with(|p| p.bg(divider_active))
                        .on_focus_visible_with(|p| {
                            p.bg(divider_active)
                                .outline(2.0, divider_active)
                                .outline_offset(1.0)
                        })
                }),
        )
        .child(
            Node::new()
                .test_id(secondary_id)
                .style(move || {
                    let is_horiz = orientation.get() == Orientation::Horizontal;
                    let secondary_ratio = (1.0 - state.with(|s| s.primary_ratio())).max(0.0);
                    if is_horiz {
                        TypedStyle::new()
                            .flex_basis_px(0.0)
                            .flex_grow(secondary_ratio)
                            .flex_shrink(1.0)
                            .min_width_px(0.0)
                            .overflow_mode(Overflow::Hidden)
                    } else {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_basis_px(0.0)
                            .flex_grow(secondary_ratio)
                            .flex_shrink(1.0)
                            .min_height_px(0.0)
                            .overflow_mode(Overflow::Hidden)
                    }
                })
                .child(secondary),
        )
}
