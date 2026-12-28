//! Styled shell components for [`crate::SidebarLayout`] and [`crate::Sidebar`].

use nativeview_abi::{EdgeInsets, InteractionEvent};
use nativeview_primitives::GlideMotion;
use nativeview_primitives::focus::{current_focused_id, notify_focus_scope_restored};
use nativeview_primitives::sidebar::{
    self as prim_sidebar, SidebarCollapseBehavior, SidebarContext, SidebarMode, use_sidebar,
};
use nativeview_reactive::{
    Callback, LocalSignal, StoredValue, create_effect, provide_context, try_use_context, untrack,
};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, Display, Overflow, PointerEvents, Position, Visibility};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
    use_node_ref, use_style_env,
};

use crate::components::layout::Separator;
use crate::components::layout::safe_area::{SafeAreaEdges, SafeAreaInsets, use_safe_area_insets};
use crate::components::layout::sidebar::chrome::use_exit_visibility_latch;
use crate::focus::Orientation;
use crate::parts::{SidebarHoverStyle, SidebarIndicatorStyle, SidebarVisualConfig};
use crate::recipes::{
    SidebarRecipe, SidebarRecipeProps, SidebarRecipeSlots, SidebarSlots, merge_slot_and_class,
    try_use_recipe_theme,
};
use crate::theme::use_theme;

/// Resolves the active [`SidebarRecipeSlots`] from [`crate::RecipeTheme`] or the default
/// [`SidebarRecipe`].
pub fn resolve_sidebar_slots(props: &SidebarRecipeProps) -> SidebarRecipeSlots {
    match try_use_recipe_theme() {
        Some(sig) => sig.with(|rt| rt.resolve_sidebar(props)),
        None => SidebarRecipe.resolve_slots(props),
    }
}

/// Reads the enclosing [`SidebarVisualConfig`] provided by [`SidebarLayout`] or [`Sidebar`].
#[inline]
pub fn use_sidebar_visual_config() -> SidebarVisualConfig {
    try_use_context::<SidebarVisualConfig>().unwrap_or_default()
}

/// Full responsive application sidebar layout composing a collapsible navigation sidebar,
/// hairline separator, and main workspace content area.
///
/// - On desktop viewports (`>= collapse_below_px`), renders the sidebar inline and smoothly
///   transitions width across [`SidebarMode::Expanded`], [`SidebarMode::Rail`], and
///   [`SidebarMode::Hidden`].
/// - On narrow/mobile viewports (`< collapse_below_px`), adapts the sidebar into a leading edge
///   modal drawer (`role="dialog"`, `aria-modal="true"`) with dismissible scrim backdrop, global
///   `Escape` dismissal, optional auto-close on route selection (`close_on_select`), RTL edge
///   mirroring, and safe-area clearance while keeping the desktop collapse mode preserved.
/// - When the `shortcuts` feature is enabled and `toggle_shortcut` is `true`, binds `Cmd+B` /
///   `Ctrl+B` to toggle the sidebar automatically.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SidebarLayout(
    #[prop(default)] active: OptTextProp,
    #[prop(optional, strip_option, into)] default_active: Option<String>,
    #[prop(optional, strip_option, into)] on_active_change: Option<Callback<Option<String>>>,
    #[prop(default)] mode: OptProp<SidebarMode>,
    #[prop(default)] default_mode: SidebarMode,
    #[prop(optional, strip_option, into)] on_mode_change: Option<Callback<SidebarMode>>,
    #[prop(default)] mobile_open: OptProp<bool>,
    #[prop(default = false)] default_mobile_open: bool,
    #[prop(optional, strip_option, into)] on_mobile_open_change: Option<Callback<bool>>,
    #[prop(default)] collapse_behavior: Prop<SidebarCollapseBehavior>,
    #[prop(default)] default_expanded: Vec<String>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = 248.0)] width_px: f32,
    #[prop(default = 60.0)] rail_width_px: f32,
    #[prop(optional, strip_option)] collapse_below_px: Option<f32>,
    #[prop(default = true)] close_on_select: bool,
    #[prop(default)] indicator_style: SidebarIndicatorStyle,
    #[prop(default)] hover_style: SidebarHoverStyle,
    #[prop(default)] glide_motion: GlideMotion,
    #[prop(default = true)] show_separator: bool,
    #[prop(default = true)] toggle_shortcut: bool,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SidebarSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    sidebar: AnyView,
    content: AnyView,
) -> impl View {
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let slot_root = slots.root.clone();

    let visual_cfg = SidebarVisualConfig {
        indicator_style,
        hover_style,
        glide_motion,
        width_px,
        rail_width_px,
        slots,
    };
    provide_context(visual_cfg);

    let inner = AnyView::new(
        SidebarLayoutInner::builder()
            .collapse_below_px(collapse_below_px)
            .width_px(width_px)
            .close_on_select(close_on_select)
            .show_separator(show_separator)
            .toggle_shortcut(toggle_shortcut)
            .sidebar(sidebar)
            .content(content)
            .build(),
    );

    let root_class = Prop::Derived(Box::new(move || {
        let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
            indicator: indicator_style,
            rail: false,
            active: false,
            disabled: false,
        });
        merge_slot_and_class(resolved.root, slot_root.clone(), class_copy.get())
    }));

    let mut root_b = prim_sidebar::Root::builder()
        .active(active)
        .mode(mode)
        .default_mode(default_mode)
        .mobile_open(mobile_open)
        .default_mobile_open(default_mobile_open)
        .collapse_behavior(collapse_behavior)
        .default_expanded(default_expanded)
        .direction(direction)
        .id(id)
        .test_id(test_id)
        .class(root_class)
        .nv_style(OptProp::Derived(Box::new(move || nv_copy.get())))
        .with(with)
        .children(inner);

    if let Some(da) = default_active {
        root_b = root_b.default_active(da);
    }
    if let Some(cb) = on_active_change {
        root_b = root_b.on_active_change(cb);
    }
    if let Some(cb) = on_mode_change {
        root_b = root_b.on_mode_change(cb);
    }
    if let Some(cb) = on_mobile_open_change {
        root_b = root_b.on_mobile_open_change(cb);
    }
    root_b.build()
}

#[component]
#[allow(clippy::too_many_arguments)]
fn SidebarLayoutInner(
    collapse_below_px: Option<f32>,
    width_px: f32,
    close_on_select: bool,
    show_separator: bool,
    toggle_shortcut: bool,
    sidebar: AnyView,
    content: AnyView,
) -> impl View {
    let ctx = use_sidebar();
    if let Some(ref c) = ctx {
        c.set_panel_width_px(width_px);
    }

    #[cfg(feature = "shortcuts")]
    if toggle_shortcut && let Some(ref c) = ctx {
        let c_sc = c.clone();
        crate::shortcuts::use_shortcut(
            crate::shortcuts::ShortcutSpec::physical(
                crate::shortcuts::ModFlags::PRIMARY,
                crate::shortcuts::PhysicalKeyCode::KeyB,
            ),
            move || c_sc.toggle(),
        );
    }
    #[cfg(not(feature = "shortcuts"))]
    let _ = toggle_shortcut;

    // Auto-close mobile drawer when user selects a route inside it.
    if close_on_select && let Some(ref c) = ctx {
        let c_sel = c.clone();
        let prev_active = LocalSignal::new(untrack(|| c_sel.active_id()));
        create_effect(move || {
            let cur = c_sel.active_id();
            if untrack(|| prev_active.get()) != cur {
                let _ = prev_active.try_set(cur);
                if untrack(|| c_sel.is_mobile() && c_sel.is_mobile_open()) {
                    c_sel.set_mobile_open(false);
                }
            }
        });
    }

    // Save pre-drawer focus on mobile open and restore focus when the modal drawer closes.
    let origin_focus: StoredValue<Option<String>> = StoredValue::new(None);
    if let Some(ref c) = ctx {
        let c_focus = c.clone();
        let was_mobile_open =
            LocalSignal::new(untrack(|| c_focus.is_mobile() && c_focus.is_mobile_open()));
        create_effect(move || {
            let now_open = c_focus.is_mobile() && c_focus.is_mobile_open();
            let prev = untrack(|| was_mobile_open.get());
            if now_open != prev {
                let _ = was_mobile_open.try_set(now_open);
                if now_open {
                    let _ = origin_focus.try_set(current_focused_id());
                } else if let Some(prev_id) = origin_focus.try_with(|s| s.clone()).ok().flatten() {
                    let _ = origin_focus.try_set(None);
                    notify_focus_scope_restored(&prev_id);
                }
            }
        });
    }

    let backdrop_shown = {
        let ctx_b = ctx.clone();
        use_exit_visibility_latch(
            move || {
                ctx_b
                    .as_ref()
                    .is_some_and(|c| c.is_mobile() && c.is_mobile_open())
            },
            190,
        )
    };
    let drawer_shown = {
        let ctx_d = ctx.clone();
        use_exit_visibility_latch(
            move || {
                ctx_d.as_ref().is_none_or(|c| {
                    if c.is_mobile() {
                        c.is_mobile_open()
                    } else {
                        !c.is_hidden()
                    }
                })
            },
            280,
        )
    };

    // Zero-layout global `Escape` listener active strictly while the mobile drawer is open so
    // `Escape` dismisses even when focus remains on `SidebarTrigger` outside the drawer.
    let ctx_esc_active = ctx.clone();
    let ctx_esc_key = ctx.clone();
    let escape_listener = Node::new()
        .data_slot("sidebar-mobile-escape")
        .style(TypedStyle::new().display(Display::None))
        .global_key_target(move || {
            ctx_esc_active
                .as_ref()
                .is_some_and(|c| c.is_mobile() && c.is_mobile_open())
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Escape" | "Esc")
                && let Some(ref c) = ctx_esc_key
                && untrack(|| c.is_mobile() && c.is_mobile_open())
            {
                cx.prevent_default();
                cx.stop_propagation();
                c.set_mobile_open(false);
            }
        });

    let ctx_backdrop = ctx.clone();
    let ctx_backdrop_press = ctx.clone();
    let backdrop = Node::new()
        .data_slot("sidebar-mobile-backdrop")
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let open = ctx_backdrop
                .as_ref()
                .is_some_and(|c| c.is_mobile() && c.is_mobile_open());
            let shown = backdrop_shown.get();
            let env = use_style_env();
            let theme = use_theme();
            let mut s = TypedStyle::new()
                .position(Position::Fixed)
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .z_index(40)
                .bg(theme.scrim)
                .opacity(if open { 1.0 } else { 0.0 })
                .visibility(if shown {
                    Visibility::Visible
                } else {
                    Visibility::Hidden
                })
                .pointer_events(if open {
                    PointerEvents::Auto
                } else {
                    PointerEvents::None
                });
            if !env.reduced_motion {
                s = s.transition_opacity().duration_ms(180).ease_out();
            }
            s
        })
        .on_press(move |_| {
            if let Some(ref c) = ctx_backdrop_press {
                c.set_mobile_open(false);
            }
        });

    let drawer_ref = use_node_ref();
    let ctx_rail = ctx.clone();
    let ctx_aria_role = ctx.clone();
    let ctx_aria_modal = ctx.clone();
    let ctx_aria_hidden = ctx.clone();
    let ctx_tab_trap = ctx.clone();
    let drawer_slot = Node::new()
        .data_slot("sidebar-desktop-slot")
        .with(drawer_ref)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if cx.event().key() != "Tab" {
                return;
            }
            let is_modal = ctx_tab_trap
                .as_ref()
                .is_some_and(|c| untrack(|| c.is_mobile() && c.is_mobile_open()));
            if !is_modal {
                return;
            }
            let Some(root_id) = drawer_ref.peek() else {
                return;
            };
            if prim_sidebar::trap_sidebar_drawer_tab(
                cx.store(),
                root_id,
                cx.target(),
                cx.event().shift(),
            ) {
                cx.prevent_default();
                cx.stop_propagation();
            }
        })
        .aria(
            AriaProps::new()
                .role(move || {
                    ctx_aria_role
                        .as_ref()
                        .is_some_and(|c| c.is_mobile() && c.is_mobile_open())
                        .then_some(AriaRole::Dialog)
                })
                .modal(move || {
                    ctx_aria_modal
                        .as_ref()
                        .is_some_and(|c| c.is_mobile() && c.is_mobile_open())
                })
                .hidden(move || {
                    ctx_aria_hidden
                        .as_ref()
                        .is_some_and(|c| (c.is_mobile() && !c.is_mobile_open()) || c.is_hidden())
                }),
        )
        .style(move || {
            let is_mobile = ctx_rail.as_ref().is_some_and(SidebarContext::is_mobile);
            let mobile_open = ctx_rail
                .as_ref()
                .is_some_and(SidebarContext::is_mobile_open);
            let is_hidden = ctx_rail.as_ref().is_some_and(SidebarContext::is_hidden);
            let shown = drawer_shown.get();
            let is_rtl = ctx_rail
                .as_ref()
                .map_or_else(|| use_style_env().is_rtl, SidebarContext::is_rtl);
            let drawer_w = ctx_rail
                .as_ref()
                .map_or(width_px, SidebarContext::panel_width_px)
                .max(width_px);
            let env = use_style_env();
            let theme = use_theme();

            if is_mobile {
                let offset = if mobile_open {
                    0.0
                } else if is_rtl {
                    drawer_w + 24.0
                } else {
                    -(drawer_w + 24.0)
                };
                let mut s = TypedStyle::new()
                    .position(Position::Fixed)
                    .inset_top_px(0.0)
                    .inset_bottom_px(0.0)
                    .z_index(50)
                    .translate_x(offset)
                    .visibility(if shown {
                        Visibility::Visible
                    } else {
                        Visibility::Hidden
                    })
                    .pointer_events(if mobile_open {
                        PointerEvents::Auto
                    } else {
                        PointerEvents::None
                    });
                s = if is_rtl {
                    s.inset_right_px(0.0)
                        .border_left_width(1.0)
                        .border_color(theme.border.default)
                } else {
                    s.inset_left_px(0.0)
                        .border_right_width(1.0)
                        .border_color(theme.border.default)
                };
                if !env.reduced_motion {
                    s = s.transition_transform().spring_snappy();
                }
                s
            } else if is_hidden {
                // Keep mounted (not `Display::None`) and latch `Visibility::Visible` across the
                // desktop width collapse so `Sidebar` animates smoothly down to `0px`, while
                // `PointerEvents::None` + `aria-hidden` keep collapsed content inert immediately.
                TypedStyle::new()
                    .flex_row()
                    .height_pct(100.0)
                    .flex_shrink(0.0)
                    .overflow_mode(Overflow::Hidden)
                    .visibility(if shown {
                        Visibility::Visible
                    } else {
                        Visibility::Hidden
                    })
                    .pointer_events(PointerEvents::None)
            } else {
                TypedStyle::new()
                    .flex_row()
                    .height_pct(100.0)
                    .flex_shrink(0.0)
            }
        })
        .child(sidebar);

    let sep_view: AnyView = if show_separator {
        let ctx_sep = ctx.clone();
        AnyView::new(
            Separator::builder()
                .orientation(Orientation::Vertical)
                .nv_style(OptProp::Derived(Box::new(move || {
                    let hide = ctx_sep
                        .as_ref()
                        .is_some_and(|c| c.is_mobile() || c.is_hidden());
                    hide.then(|| TypedStyle::new().display(Display::None))
                })))
                .build(),
        )
    } else {
        AnyView::new(())
    };

    let mut host = Node::new()
        .data_slot("sidebar-layout-inner")
        .class(tw!("flex-row w-full h-full min-h-0 flex-1"))
        .child(escape_listener)
        .child(backdrop)
        .child(drawer_slot)
        .child(sep_view)
        .child(content);

    if let (Some(bp), Some(c)) = (collapse_below_px, ctx) {
        host = host.on_resize(move |cx| {
            let w = cx.event().width();
            if w.is_finite() && w > 0.0 {
                c.set_mobile(w < bp);
            }
        });
    }

    host
}

/// Styled navigation sidebar panel (`role="navigation"`).
///
/// Works both inside [`SidebarLayout`] and standalone inside custom layouts (`AppShell`,
/// `SplitPane`, `DockLayout`). Smoothly animates width between `Expanded`, `Rail`, and `Hidden`
/// while respecting `prefers-reduced-motion` and RTL-mirrored safe-area edge insets.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Sidebar(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] width_px: OptProp<f32>,
    #[prop(default)] rail_width_px: OptProp<f32>,
    /// Safe-area edges padded inside the sidebar. Defaults to logical leading + vertical edges
    /// (`VERTICAL | LEFT` in LTR, `VERTICAL | RIGHT` in RTL).
    #[prop(default)]
    safe_area: OptProp<SafeAreaEdges>,
    #[prop(default)] indicator_style: OptProp<SidebarIndicatorStyle>,
    #[prop(default)] hover_style: OptProp<SidebarHoverStyle>,
    #[prop(default)] glide_motion: OptProp<GlideMotion>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: OptProp<SidebarSlots>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_sidebar();
    let parent_cfg = use_sidebar_visual_config();
    let width_copy = width_px.into_copy();
    let rail_copy = rail_width_px.into_copy();
    let safe_area_copy = safe_area.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();

    let eff_indicator = untrack(|| indicator_style.get()).unwrap_or(parent_cfg.indicator_style);
    let eff_hover = untrack(|| hover_style.get()).unwrap_or(parent_cfg.hover_style);
    let eff_motion = untrack(|| glide_motion.get()).unwrap_or(parent_cfg.glide_motion);
    let eff_slots = untrack(|| slots.get()).unwrap_or_else(|| parent_cfg.slots.clone());
    let eff_width = untrack(|| width_copy.get()).unwrap_or(parent_cfg.width_px);
    let eff_rail_width = untrack(|| rail_copy.get()).unwrap_or(parent_cfg.rail_width_px);

    if let Some(ref c) = ctx {
        let c_w = c.clone();
        create_effect(move || {
            c_w.set_panel_width_px(width_copy.get().unwrap_or(eff_width));
        });
    }

    let slot_panel = eff_slots.panel.clone();
    provide_context(SidebarVisualConfig {
        indicator_style: eff_indicator,
        hover_style: eff_hover,
        glide_motion: eff_motion,
        width_px: eff_width,
        rail_width_px: eff_rail_width,
        slots: eff_slots,
    });

    let ctx_cls = ctx.clone();
    let panel_class = Prop::Derived(Box::new(move || {
        let is_rail = ctx_cls.as_ref().is_some_and(SidebarContext::is_rail);
        let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
            indicator: eff_indicator,
            rail: is_rail,
            active: false,
            disabled: false,
        });
        merge_slot_and_class(resolved.panel, slot_panel.clone(), class_copy.get())
    }));

    let panel_style = OptProp::Derived(Box::new(move || {
        let env = use_style_env();
        let mode = ctx
            .as_ref()
            .map_or(SidebarMode::Expanded, SidebarContext::mode);
        let is_mobile = ctx.as_ref().is_some_and(SidebarContext::is_mobile);
        let is_rtl = ctx.as_ref().map_or(env.is_rtl, SidebarContext::is_rtl);
        let w = width_copy.get().unwrap_or(eff_width);
        let rw = rail_copy.get().unwrap_or(eff_rail_width);
        let target_w = if is_mobile {
            w
        } else {
            match mode {
                SidebarMode::Expanded => w,
                SidebarMode::Rail => rw,
                SidebarMode::Hidden => 0.0,
            }
        };
        let default_edges = if is_rtl {
            SafeAreaEdges::VERTICAL | SafeAreaEdges::RIGHT
        } else {
            SafeAreaEdges::VERTICAL | SafeAreaEdges::LEFT
        };
        let safe = use_safe_area_insets().masked(safe_area_copy.get().unwrap_or(default_edges));
        let mut s = TypedStyle::new()
            .width_px(target_w)
            .overflow_mode(Overflow::Hidden);
        if !env.reduced_motion {
            s = s.transition_layout().duration_ms(200).ease_out();
        }
        if safe != SafeAreaInsets::ZERO {
            s = s.add_padding_insets(EdgeInsets {
                top: safe.top,
                right: safe.right,
                bottom: safe.bottom,
                left: safe.left,
            });
        }
        Some(s.merge_opt(nv_copy.get().as_ref()))
    }));

    prim_sidebar::Panel::builder()
        .accessibility_label(accessibility_label)
        .test_id(test_id)
        .class(panel_class)
        .nv_style(panel_style)
        .with(with)
        .children(children)
        .build()
}
