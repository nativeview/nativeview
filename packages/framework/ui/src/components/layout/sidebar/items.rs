//! Styled navigation body, sections, gliding active/hover indicators, and interactive
//! [`SidebarItem`] rows for [`crate::Sidebar`].

use std::borrow::Cow;

use nativeview_primitives::glide::{
    DEFAULT_GLIDE_FADE_MS, DEFAULT_GLIDE_LEAVE_GRACE_MS, DEFAULT_GLIDE_WARM_WINDOW_MS, GlideFit,
    GlideSource,
};
use nativeview_primitives::sidebar::{self as prim_sidebar, SidebarContext, use_sidebar};
use nativeview_reactive::{Callback, CopyProp, untrack};
use nativeview_style::{StyleSpec, TypedStyle, tw};
use nativeview_tables::tables::{AriaTriState, Display, ScrollAxes};
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, ScrollProps, Show, Text, TextProp,
    View, component, use_style_env,
};

use crate::components::layout::Separator;
use crate::components::layout::sidebar::shell::{resolve_sidebar_slots, use_sidebar_visual_config};
#[cfg(feature = "overlays")]
use crate::components::overlays::{Tooltip, TooltipGroup};
use crate::focus::Orientation;
use crate::parts::{SidebarHoverStyle, SidebarIndicatorStyle};
#[cfg(feature = "overlays")]
use crate::positioning::{Placement, PositionOptions};
#[cfg(feature = "overlays")]
use crate::recipes::TooltipSlots;
use crate::recipes::{SidebarRecipeProps, merge_slot_and_class};

/// Scrollable navigation body hosting the isolated `glide::Scope`, automatic gliding active
/// indicator, and automatic gliding hover highlight for all descendant [`SidebarItem`]s and
/// [`crate::SidebarSubgroup`]s.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SidebarBody(
    #[prop(default = DEFAULT_GLIDE_WARM_WINDOW_MS)] warm_window_ms: u32,
    #[prop(default = DEFAULT_GLIDE_LEAVE_GRACE_MS)] leave_grace_ms: u32,
    #[prop(default = DEFAULT_GLIDE_FADE_MS)] fade_ms: u32,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_sidebar();
    let cfg = use_sidebar_visual_config();
    let class_copy = class.into_copy();
    let slot_body = cfg.slots.body.clone();
    let slot_active = cfg.slots.active_indicator.clone();
    let slot_hover = cfg.slots.hover_indicator.clone();
    let ind_style = cfg.indicator_style;
    let hover_style = cfg.hover_style;
    let motion = cfg.glide_motion;

    let active_indicator: AnyView = if ind_style == SidebarIndicatorStyle::None {
        AnyView::new(())
    } else {
        let fit = match ind_style {
            SidebarIndicatorStyle::AccentBar => GlideFit::LeadingBar { thickness_px: 3.0 },
            _ => GlideFit::Fill,
        };
        let active_cls = Prop::Derived(Box::new(move || {
            let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
                indicator: ind_style,
                rail: false,
                active: true,
                disabled: false,
            });
            resolved.active_indicator.merge(slot_active.clone())
        }));
        AnyView::new(
            prim_sidebar::ActiveIndicator::builder()
                .fit(fit)
                .motion(motion)
                .fade_ms(fade_ms)
                .z_index(0)
                .class(active_cls)
                .build(),
        )
    };

    let hover_indicator: AnyView = match hover_style {
        SidebarHoverStyle::Glide | SidebarHoverStyle::GlideAll => {
            let src = if hover_style == SidebarHoverStyle::GlideAll {
                GlideSource::Hover
            } else {
                GlideSource::HoverExcludingActive
            };
            let hover_cls = Prop::Derived(Box::new(move || {
                let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
                    indicator: ind_style,
                    rail: false,
                    active: false,
                    disabled: false,
                });
                resolved.hover_indicator.merge(slot_hover.clone())
            }));
            AnyView::new(
                prim_sidebar::HoverIndicator::builder()
                    .source(src)
                    .fit(GlideFit::Fill)
                    .motion(motion)
                    .fade_ms(fade_ms)
                    .z_index(0)
                    .class(hover_cls)
                    .build(),
            )
        }
        SidebarHoverStyle::Subtle | SidebarHoverStyle::None => AnyView::new(()),
    };

    let mut scroll_mods = ModifierList::new();
    scroll_mods.push(ScrollProps::new().axes(ScrollAxes::Vertical));
    scroll_mods.extend_list(with);

    let scoped_body = AnyView::new(
        prim_sidebar::Body::builder()
            .warm_window_ms(warm_window_ms)
            .leave_grace_ms(leave_grace_ms)
            .class(tw!("flex-col w-full gap-0.5"))
            .children(AnyView::new((hover_indicator, active_indicator, children)))
            .build(),
    );

    #[cfg(feature = "overlays")]
    let body_child = AnyView::new(
        TooltipGroup::builder()
            .open_delay_ms(220)
            .warm_window_ms(300)
            .children(scoped_body)
            .build(),
    );
    #[cfg(not(feature = "overlays"))]
    let body_child = scoped_body;

    Node::new()
        .test_id(test_id)
        .data_slot("sidebar-body-scroll")
        .with(scroll_mods)
        .class(move || {
            let is_rail = ctx.as_ref().is_some_and(SidebarContext::is_rail);
            let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
                indicator: ind_style,
                rail: is_rail,
                active: false,
                disabled: false,
            });
            merge_slot_and_class(resolved.body, slot_body.clone(), class_copy.get())
        })
        .style_opt(nv_style)
        .child(body_child)
}

/// Logical navigation section inside [`SidebarBody`].
#[component]
pub fn SidebarGroup(
    #[prop(default)] label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_sidebar();
    let cfg = use_sidebar_visual_config();
    let class_copy = class.into_copy();
    let label_copy = label.into_copy();
    let has_label = label_copy.is_reactive() || untrack(|| label_copy.get().is_some());
    let slot_group = cfg.slots.group;

    let heading: AnyView = if has_label {
        AnyView::new(
            SidebarGroupLabel::builder()
                .label(TextProp::Derived(Box::new(move || {
                    label_copy.get().unwrap_or(Cow::Borrowed(""))
                })))
                .build(),
        )
    } else {
        AnyView::new(())
    };

    prim_sidebar::Group::builder()
        .accessibility_label(OptTextProp::Derived(Box::new(move || label_copy.get())))
        .test_id(test_id)
        .class(move || {
            let is_rail = ctx.as_ref().is_some_and(SidebarContext::is_rail);
            let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
                indicator: cfg.indicator_style,
                rail: is_rail,
                active: false,
                disabled: false,
            });
            merge_slot_and_class(resolved.group, slot_group.clone(), class_copy.get())
        })
        .nv_style(nv_style)
        .with(with)
        .children(AnyView::new((heading, children)))
        .build()
}

/// Section heading inside [`SidebarGroup`]; automatically collapses into a quiet horizontal
/// divider when the enclosing sidebar enters [`nativeview_primitives::SidebarMode::Rail`].
#[component]
pub fn SidebarGroupLabel(
    label: TextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let ctx = use_sidebar();
    let cfg = use_sidebar_visual_config();
    let class_copy = class.into_copy();
    let label_copy = label.into_copy();
    let nv_copy = nv_style.into_copy();
    let slot_label = cfg.slots.group_label;

    let ctx_lbl = ctx.clone();
    let label_node = prim_sidebar::GroupLabel::builder()
        .class(move || {
            let resolved = resolve_sidebar_slots(&SidebarRecipeProps::default());
            merge_slot_and_class(resolved.group_label, slot_label.clone(), class_copy.get())
        })
        .nv_style(OptProp::Derived(Box::new(move || {
            let rail = ctx_lbl.as_ref().is_some_and(SidebarContext::is_rail);
            let mut s = if rail {
                TypedStyle::new().display(Display::None)
            } else {
                TypedStyle::new()
            };
            if let Some(ref extra) = nv_copy.get() {
                s.merge(extra);
            }
            Some(s)
        })))
        .children(AnyView::new(Text(move || label_copy.get())))
        .build();

    let ctx_sep = ctx.clone();
    let sep_node = Separator::builder()
        .orientation(Orientation::Horizontal)
        .class(tw!("my-1.5 w-6"))
        .nv_style(OptProp::Derived(Box::new(move || {
            let rail = ctx_sep.as_ref().is_some_and(SidebarContext::is_rail);
            (!rail).then(|| TypedStyle::new().display(Display::None))
        })))
        .build();

    let ctx_host = ctx;
    Node::new()
        .test_id(test_id)
        .data_slot("sidebar-group-label-host")
        .class(move || {
            if ctx_host.as_ref().is_some_and(SidebarContext::is_rail) {
                tw!("flex-row justify-center w-full")
            } else {
                tw!("w-full")
            }
        })
        .with(with)
        .child(label_node)
        .child(sep_node)
}

/// Interactive navigation row participating in selection (`aria-current="page"`), roving tree
/// keyboard navigation, icon-rail adaptation with hover/focus tooltips, and both active and hover
/// gliding indicators.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SidebarItem(
    #[prop(into)] value: String,
    label: TextProp,
    #[prop(optional, strip_option)] icon: Option<AnyView>,
    #[prop(optional, strip_option)] badge: Option<AnyView>,
    #[prop(optional, strip_option)] trailing: Option<AnyView>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = true)] selectable: bool,
    #[prop(default = false)] has_children: bool,
    /// Attaches the gliding anchor target directly onto this item (`true` by default; set `false`
    /// inside composite rows such as selectable [`crate::SidebarSubgroup`] where the outer row
    /// owns the single anchor target).
    #[prop(default = true)]
    attach_glide_target: bool,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let ctx = use_sidebar();
    let cfg = use_sidebar_visual_config();
    let label_copy = label.into_copy();
    let dis_copy = disabled.into_copy();
    let class_copy = class.into_copy();
    let slot_item = cfg.slots.item;
    let slot_icon = cfg.slots.item_icon;
    let slot_label = cfg.slots.item_label;
    let slot_badge = cfg.slots.item_badge;
    let ind_style = cfg.indicator_style;
    let hover_style = cfg.hover_style;

    let v_active = value.clone();
    let ctx_active = ctx.clone();
    let is_active = move || {
        ctx_active
            .as_ref()
            .is_some_and(|c| c.is_active(&v_active) || c.has_collapsed_active_descendant(&v_active))
    };

    let ctx_rail = ctx.clone();
    let is_rail = move || ctx_rail.as_ref().is_some_and(SidebarContext::is_rail);

    let a11y_label = match accessibility_label {
        OptTextProp::Static(None) => OptTextProp::Derived(Box::new(move || Some(label_copy.get()))),
        other => other,
    };

    let is_active_cls = is_active.clone();
    let is_rail_cls = is_rail.clone();
    let item_class = Prop::Derived(Box::new(move || {
        let active = is_active_cls();
        let rail = is_rail_cls();
        let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
            indicator: ind_style,
            rail,
            active,
            disabled: dis_copy.get(),
        });
        let mut base = merge_slot_and_class(resolved.item, slot_item.clone(), class_copy.get());
        if hover_style == SidebarHoverStyle::Subtle && !active && !dis_copy.get() {
            base = base.merge(tw!("hover:bg-foreground/5"));
        }
        base
    }));

    let is_active_icon = is_active.clone();
    let icon_node: AnyView = if let Some(ic) = icon {
        AnyView::new(
            Node::new()
                .data_slot("sidebar-item-icon")
                .class(move || {
                    let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
                        indicator: ind_style,
                        rail: false,
                        active: is_active_icon(),
                        disabled: dis_copy.get(),
                    });
                    resolved.item_icon.merge(slot_icon.clone())
                })
                .child(ic),
        )
    } else {
        let is_rail_fb = is_rail.clone();
        AnyView::new(Show::new(
            Prop::Derived(Box::new(is_rail_fb)),
            move || {
                Text(move || {
                    label_copy
                        .get()
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_default()
                })
                .class(tw!("text-xs font-semibold text-foreground"))
            },
        ))
    };

    let is_active_lbl = is_active.clone();
    let is_rail_lbl = is_rail.clone();
    let label_node = Show::new(Prop::Derived(Box::new(move || !is_rail_lbl())), move || {
        let sl = slot_label.clone();
        let ia = is_active_lbl.clone();
        Text(move || label_copy.get())
            .data_slot("sidebar-item-label")
            .class(move || {
                let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
                    indicator: ind_style,
                    rail: false,
                    active: ia(),
                    disabled: dis_copy.get(),
                });
                resolved.item_label.merge(sl.clone())
            })
            .style(move || {
                let env = use_style_env();
                if env.reduced_motion {
                    TypedStyle::new()
                } else {
                    TypedStyle::new().transition_colors().duration_ms(140)
                }
            })
    });

    let badge_node: AnyView = if let Some(b) = badge {
        let is_active_b = is_active;
        let is_rail_b = is_rail.clone();
        AnyView::new(
            Node::new()
                .data_slot("sidebar-item-badge")
                .class(move || {
                    let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
                        indicator: ind_style,
                        rail: false,
                        active: is_active_b(),
                        disabled: dis_copy.get(),
                    });
                    resolved.item_badge.merge(slot_badge.clone())
                })
                .style(move || {
                    if is_rail_b() {
                        TypedStyle::new().display(Display::None)
                    } else {
                        TypedStyle::new()
                    }
                })
                .child(b),
        )
    } else {
        AnyView::new(())
    };

    let trailing_node: AnyView = if let Some(tr) = trailing {
        let is_rail_t = is_rail.clone();
        AnyView::new(
            Node::new()
                .data_slot("sidebar-item-trailing")
                .class(tw!("shrink-0 flex items-center"))
                .style(move || {
                    if is_rail_t() {
                        TypedStyle::new().display(Display::None)
                    } else {
                        TypedStyle::new()
                    }
                })
                .child(tr),
        )
    } else {
        AnyView::new(())
    };

    let item_value = value.clone();
    let mut b = prim_sidebar::Item::builder()
        .value(value)
        .disabled(Prop::Derived(Box::new(move || dis_copy.get())))
        .has_children(has_children)
        .selectable(selectable)
        .attach_glide_target(attach_glide_target)
        .aria_expanded(aria_expanded)
        .aria_controls(aria_controls)
        .accessibility_label(a11y_label)
        .id(id)
        .test_id(test_id)
        .class(item_class)
        .nv_style(nv_style)
        .with(with)
        .children(AnyView::new((
            icon_node,
            label_node,
            badge_node,
            trailing_node,
        )));

    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    let item_view = AnyView::new(b.build());

    // In icon-only Rail mode, wrap standalone items in a top-layer `Tooltip` (closed while
    // expanded) so hovering or focusing any compact icon reveals its label cleanly.
    if attach_glide_target {
        return wrap_rail_tooltip(ctx, &item_value, label_copy, item_view);
    }

    item_view
}

/// Wraps a sidebar row in an edge-anchored Rail-mode [`Tooltip`] (closed while expanded) so both
/// leaf [`SidebarItem`]s and selectable [`super::SidebarSubgroup`] rows reveal their labels cleanly
/// in compact icon-rail mode.
#[cfg(feature = "overlays")]
pub fn wrap_rail_tooltip(
    ctx: Option<SidebarContext>,
    value: &str,
    label: CopyProp<Cow<'static, str>>,
    child: AnyView,
) -> AnyView {
    let tip_id = match ctx.as_ref() {
        Some(c) => format!("{}-{value}-tip", c.panel_id()),
        None => format!("sidebar-{value}-tip"),
    };
    let ctx_rail = ctx.clone();
    AnyView::new(
        Tooltip::builder()
            .test_id(tip_id)
            .content(OptTextProp::Derived(Box::new(move || Some(label.get()))))
            .open(OptProp::Derived(Box::new(move || {
                (!ctx_rail.as_ref().is_some_and(SidebarContext::is_rail)).then_some(false)
            })))
            .position_options(OptProp::Derived(Box::new(move || {
                let rtl = ctx
                    .as_ref()
                    .map_or_else(|| use_style_env().is_rtl, SidebarContext::is_rtl);
                let placement = if rtl {
                    Placement::Left
                } else {
                    Placement::Right
                };
                // Full-width rail tiles sit 8px inside the rail edge (`px-2`); a 14px offset puts
                // the tooltip cleanly past the sidebar divider with 6px breathing room.
                Some(PositionOptions::new(placement).with_offset(14.0))
            })))
            .slots(TooltipSlots {
                trigger: tw!("w-full"),
                ..TooltipSlots::default()
            })
            .class(tw!("w-full"))
            .children(child)
            .build(),
    )
}

/// Passthrough fallback when the `overlays` feature is disabled.
#[cfg(not(feature = "overlays"))]
pub fn wrap_rail_tooltip(
    _ctx: Option<SidebarContext>,
    _value: &str,
    _label: CopyProp<Cow<'static, str>>,
    child: AnyView,
) -> AnyView {
    child
}

/// Wraps a compact inline sidebar chrome button (such as [`crate::SidebarTrigger`]) in a
/// Rail-mode [`Tooltip`] without stretching it to full width in Expanded or workspace toolbars.
#[cfg(feature = "overlays")]
pub fn wrap_rail_tooltip_inline(
    ctx: Option<SidebarContext>,
    value: &str,
    label: CopyProp<Cow<'static, str>>,
    child: AnyView,
) -> AnyView {
    let tip_id = match ctx.as_ref() {
        Some(c) => format!("{}-{value}-tip", c.panel_id()),
        None => format!("sidebar-{value}-tip"),
    };
    let ctx_rail = ctx.clone();
    AnyView::new(
        Tooltip::builder()
            .test_id(tip_id)
            .content(OptTextProp::Derived(Box::new(move || Some(label.get()))))
            .open(OptProp::Derived(Box::new(move || {
                (!ctx_rail.as_ref().is_some_and(SidebarContext::is_rail)).then_some(false)
            })))
            .position_options(OptProp::Derived(Box::new(move || {
                let rtl = ctx
                    .as_ref()
                    .map_or_else(|| use_style_env().is_rtl, SidebarContext::is_rtl);
                let placement = if rtl {
                    Placement::Left
                } else {
                    Placement::Right
                };
                Some(PositionOptions::new(placement).with_offset(16.0))
            })))
            .class(tw!("shrink-0"))
            .children(child)
            .build(),
    )
}

/// Passthrough fallback when the `overlays` feature is disabled.
#[cfg(not(feature = "overlays"))]
pub fn wrap_rail_tooltip_inline(
    _ctx: Option<SidebarContext>,
    _value: &str,
    _label: CopyProp<Cow<'static, str>>,
    child: AnyView,
) -> AnyView {
    child
}
