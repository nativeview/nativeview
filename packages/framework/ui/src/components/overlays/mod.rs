//! Accessible overlay components: [`Dialog`] / [`Modal`], [`Popover`], [`Tooltip`],
//! and re-exported [`DropdownMenu`] / [`MenuItem`].

pub mod bottom_sheet;
pub mod bottom_sheet_state;
pub mod context_menu;
pub mod dialog;
pub mod dropdown;
pub mod hover_card;
pub(crate) mod close;
pub mod sheet;

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{on_cleanup, untrack, Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, Overflow, OverflowWrap, OverlayLayer, TextAlign,
};
use nativeview_view::{
    component, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, View,
};

pub use self::context_menu::{
    menu_item_id_from_native, provide_native_context_menu_provider, ContextMenu,
    NativeContextMenuCallbacks, NativeContextMenuDispatcher, NativeContextMenuItem,
    NativeContextMenuProvider, NativeContextMenuRequest,
};
pub use self::dialog::{Dialog, Modal};
pub use self::hover_card::{HoverCard, HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS};
pub use crate::components::dropdown::{DropdownMenu, MenuItem};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, with_pressable_states, InteractionProps};
use crate::components::overlays::close::use_close_latch;
pub use crate::components::tooltip::Tooltip;
use crate::focus::FocusScope;
use crate::positioning::{
    compute_overlay_position, ComputedPosition, Placement, PositionOptions, Rect, Size, Viewport,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

#[derive(Default)]
pub(crate) struct TrapCleanupState {
    pub active: bool,
    pub previous_focus: Option<String>,
    pub active_focus: Option<String>,
}

/// Restores focus to `previous_focus` (or blurs active trap focus) if a modal unmounts while open.
pub(crate) fn register_trap_cleanup(
    cleanup: Rc<RefCell<TrapCleanupState>>,
    focus_scope: Option<LocalSignal<FocusScope>>,
) {
    on_cleanup(move || {
        let mut c = cleanup.borrow_mut();
        if !c.active {
            return;
        }
        c.active = false;
        let prev = c.previous_focus.take();
        let active_id = c.active_focus.take();
        drop(c);
        if let Some(scope_sig) = focus_scope {
            let _ = scope_sig.try_write(|scope| {
                if let Some(prev_id) = prev {
                    scope.register(&prev_id);
                    scope.focus(&prev_id);
                } else if let Some(aid) = active_id
                    && scope.active() == Some(aid.as_str())
                {
                    scope.blur();
                }
            });
        }
    });
}

#[inline]
pub(crate) fn resolve_anchored_position(
    anchor_rect: Option<Rect>,
    overlay_size: Option<Size>,
    viewport: Option<Viewport>,
    position_options: Option<PositionOptions>,
    default_size: Size,
) -> Option<ComputedPosition> {
    let (anchor, vp) = (anchor_rect?, viewport?);
    let size = overlay_size.unwrap_or(default_size);
    let opts = position_options.unwrap_or_default();
    Some(compute_overlay_position(anchor, size, vp, &opts))
}

/// Builds canonical `data-placement`, `data-x`, `data-y`, `data-flipped`, `data-shifted`,
/// `data-arrow-x`, `data-arrow-y` pairs for anchored popovers/menus/selects/tooltips.
pub(crate) fn anchored_position_data(
    fallback_placement: Placement,
    computed: Option<ComputedPosition>,
) -> Vec<(String, String)> {
    let placement = computed
        .map(|p| p.placement.to_string())
        .unwrap_or_else(|| fallback_placement.to_string());
    let mut data = vec![("placement".to_owned(), placement)];
    if let Some(pos) = computed {
        data.push(("x".to_owned(), format!("{:.2}", pos.x)));
        data.push(("y".to_owned(), format!("{:.2}", pos.y)));
        data.push((
            "flipped".to_owned(),
            if pos.flipped { "true" } else { "false" }.to_owned(),
        ));
        data.push((
            "shifted".to_owned(),
            if pos.shifted { "true" } else { "false" }.to_owned(),
        ));
        if let Some(ax) = pos.arrow_x {
            data.push(("arrow-x".to_owned(), format!("{ax:.2}")));
        }
        if let Some(ay) = pos.arrow_y {
            data.push(("arrow-y".to_owned(), format!("{ay:.2}")));
        }
    }
    data
}

/// Clamps an anchored overlay's `max_width` / `max_height` to the viewport-computed bounds of
/// `computed` (`[INV:dynamic-type-no-fixed-text-height]`: viewport-fitted, paired with scroll).
#[inline]
pub(crate) fn apply_anchored_viewport_bounds(
    mut style: TypedStyle,
    computed: Option<ComputedPosition>,
) -> TypedStyle {
    if let Some(pos) = computed {
        if let Some(mw) = pos.max_width {
            style = style.max_width_px(mw);
        }
        if let Some(mh) = pos.max_height {
            style = style.max_height_px(mh);
        }
    }
    style
}

/// Accessible anchored popover (`aria-expanded`, `aria-controls`, `Escape` dismiss) with
/// automatic runtime anchor resolution via `Overlay::anchor_id` (CSS Anchor Positioning / JS
/// fallback on Web; `LaidOutScene::compute_resolved_overlay` across Skia and all native hosts,
/// including inline [`crate::TextSpan`] anchors). Pass `anchor_id` to anchor to an external node
/// instead of the built-in trigger; `anchor_rect` and `viewport` are optional overrides.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Popover(
    open: Prop<bool>,
    trigger_label: TextProp,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default)] anchor_id: OptTextProp,
    #[prop(default)] placement: OptProp<Placement>,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_copy = open.into_copy();
    let close_esc_copy = close_on_escape.into_copy();
    let anchor_id_copy = anchor_id.into_copy();
    let placement_copy = placement.into_copy();
    let anchor_rect = anchor_rect.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let nv_style = nv_style.into_copy();

    let latch = use_close_latch(open_copy);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-popover", tid_init.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let content_id = format!("{base_id}-content");

    let controlled = on_open_change.is_some();
    let trigger_invoker = crate::components::html_tables::html_invoker_mod(
        OptTextProp::Static(Some(Cow::Borrowed("button"))),
        OptTextProp::default(),
        OptTextProp::default(),
        OptTextProp::Static((!controlled).then_some(Cow::Borrowed("toggle-popover"))),
        OptTextProp::Static((!controlled).then(|| Cow::Owned(content_id.clone()))),
        OptTextProp::Static((!controlled).then(|| Cow::Owned(content_id.clone()))),
        OptTextProp::Static((!controlled).then_some(Cow::Borrowed("toggle"))),
    );

    let trigger_id_panel = trigger_id.clone();
    let content_id_panel = content_id.clone();
    let content_view = Show::new(
        Prop::Derived(Box::new(move || keep_mounted || open_copy.get())),
        move || {
            let tid_inner = trigger_id_panel.clone();
            let cid_inner = content_id_panel.clone();
            let children = children.clone();

            let compute_pos = move || {
                let theme = use_theme();
                let opts = position_options.get().unwrap_or_else(|| {
                    placement_copy
                        .get()
                        .map(PositionOptions::new)
                        .unwrap_or_default()
                });
                let est_scale = theme.text_scale.clamp(1.0, 2.5);
                let computed = resolve_anchored_position(
                    anchor_rect.get(),
                    overlay_size.get(),
                    viewport.get(),
                    Some(opts.clone()),
                    Size::new(240.0 * est_scale, 140.0 * est_scale),
                );
                (opts, computed)
            };

            let popover_mod = crate::components::html_tables::html_popover_mod(move || {
                let is_open = open_copy.get();
                let (opts, computed) = compute_pos();
                let data = anchored_position_data(opts.placement, computed);
                let effective_anchor = anchor_id_copy
                    .get()
                    .filter(|s| !s.is_empty())
                    .map(Cow::into_owned)
                    .unwrap_or_else(|| tid_inner.clone());
                (
                    is_open,
                    OverlaySpec::anchored(
                        OverlayLayer::Popover,
                        effective_anchor,
                        is_open,
                        opts,
                    )
                    .with_close_on_escape(close_esc_copy.get()),
                    data,
                )
            });

            Node::new()
                .debug_id(cid_inner.clone())
                .test_id(cid_inner)
                .with(popover_mod)
                .aria(AriaProps::new().role(AriaRole::Dialog))
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .style(move || {
                    let theme = use_theme();
                    let (_, computed) = compute_pos();
                    let panel_style = TypedStyle::new()
                        .flex_col()
                        .min_width_px(180.0)
                        .max_width_pct(100.0)
                        .max_height_pct(85.0)
                        .overflow_y(Overflow::Auto)
                        .overflow_wrap(OverflowWrap::BreakWord)
                        .padding(theme.spacing.md)
                        .gap(theme.spacing.sm)
                        .z_index(Layer::Popover.z())
                        .surface(TypedSurfaceStyle {
                            background: theme.surface.overlay,
                            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                            border_color: theme.border.default,
                            border_radius: theme.radius.md,
                            opacity: 1.0,
                            box_shadow: theme.elevation.overlay,
                        });
                    apply_anchored_viewport_bounds(panel_style, computed)
                })
                .on_custom("close", move |_| {
                    let _ = latch.close(on_open_change);
                })
                .child(children.call())
        },
    );

    Node::new()
        .test_id(base_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.xs)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(
            Node::new()
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .with(trigger_invoker)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .expanded(move || {
                            Some(if open_copy.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        })
                        .controls(content_id),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .style(move || {
                    let theme = use_theme();
                    with_pressable_states(
                        TypedStyle::new()
                            .min_width_px(0.0)
                            .min_height_px(theme.scaled_control_px(36.0))
                            .padding_xy(theme.spacing.md, theme.spacing.sm)
                            .justify_content(FlexJustify::Center)
                            .align_items(FlexAlign::Center)
                            .surface(TypedSurfaceStyle {
                                background: theme.surface.base,
                                border_width: 1.0,
                                border_color: theme.border.default,
                                border_radius: theme.radius.md,
                                opacity: 1.0,
                                box_shadow: None,
                            }),
                        &theme,
                        theme.surface.base,
                        false,
                    )
                })
                .on_press(move |_| latch.toggle(on_open_change))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if crate::components::actions::is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        latch.toggle(on_open_change);
                    }
                })
                .child(Text(trigger_label).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .line_height_ratio(theme.typography.body.line_height)
                        .text_style(TypedTextStyle {
                            color: theme.text.primary,
                            font_size: theme.typography.body.size,
                            font_weight: 500,
                            text_align: TextAlign::Center,
                            opacity: 1.0,
                        })
                })),
        )
        .child(content_view)
}
