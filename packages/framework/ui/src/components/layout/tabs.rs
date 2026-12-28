//! Accessible Tabs compound component: [`TabsRoot`], [`TabList`], [`TabTrigger`], and [`TabPanel`].
//!
//! Emits WAI-ARIA `tablist`/`tab`/`tabpanel`, `aria-selected`, `aria-controls`,
//! `aria-labelledby`, and roving `tabIndex` with keyboard arrow/`Home`/`End` navigation
//! powered by [`RovingFocus`].

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_primitives::glide::{
    self as prim_glide, GlideFit, GlideMotion, GlideSource, glide_target_mod,
};
use nativeview_reactive::{Callback, create_effect, on_cleanup, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle, tw};
use nativeview_tables::tables::{AriaOrientation, AriaRole, AriaTriState, Interaction, Scroll};
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show,
    TypedEventModifier, View, WhenModifier, component, table_effect, table_fn,
    use_controlled_signal, use_node_ref,
};

use crate::components::actions::{PressActivationKeys, Pressable};
use crate::components::interactive::{InteractionProps, use_instance_id};
use crate::focus::Orientation;
use crate::recipes::{
    TabsRecipe, TabsRecipeProps, TabsSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::use_theme;

pub use crate::parts::{TabListVariant, TabsContext};

fn resolve_tabs_slots(
    recipe_theme: Option<nativeview_reactive::LocalSignal<crate::recipes::RecipeTheme>>,
    props: &TabsRecipeProps,
) -> TabsSlots {
    match recipe_theme {
        Some(sig) => sig.with(|rt| rt.resolve_tabs(props)),
        None => TabsRecipe.resolve_slots(props),
    }
}

/// Root provider for a tabbed interface.
#[component]
pub fn TabsRoot(
    #[prop(default)] value: OptTextProp,
    #[prop(default, into)] default_value: String,
    #[prop(default)] orientation: Orientation,
    #[prop(default = true)] has_panels: bool,
    #[prop(optional, strip_option, into)] id_prefix: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    /// Invoked when the user explicitly re-activates (click, `Enter`, or `Space`) the already
    /// active tab, enabling iOS-style scroll-to-top / root-state reset without firing on arrow
    /// navigation.
    #[prop(optional, strip_option, into)]
    on_reselect: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: TabsSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let controlled_opt = match value {
        OptTextProp::Static(None) => OptProp::Static(None),
        OptTextProp::Static(Some(s)) => OptProp::Static(Some(s.into_owned())),
        reactive => {
            let copy = reactive.into_copy();
            OptProp::Derived(Box::new(move || {
                copy.get().map(std::borrow::Cow::into_owned)
            }))
        }
    };
    let active = use_controlled_signal(controlled_opt, default_value, on_change);
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let prefix = use_instance_id(
        "tabs",
        id_prefix
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(tid_str.as_deref()),
    );

    let root_slot = slots.root.clone();
    let root_node = use_node_ref();
    let ctx = TabsContext::provide(active, root_node, orientation, prefix, slots);
    ctx.set_has_panels(has_panels);
    ctx.set_on_reselect(on_reselect);

    let class = class.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let is_vertical = orientation == Orientation::Vertical;
    let root_class = Prop::Derived(Box::new(move || {
        let props = TabsRecipeProps {
            selected: false,
            disabled: false,
            vertical: is_vertical,
            glass: false,
            floating_pill: false,
        };
        let resolved = resolve_tabs_slots(recipe_theme, &props);
        merge_slot_and_class(resolved.root, root_slot.clone(), class.get())
    }));

    Node::new()
        .node_ref(root_node)
        .test_id(test_id)
        .data_slot("tabs-root")
        .with(with)
        .class(root_class)
        .style_opt(nv_style)
        .child(children)
}

/// Container for [`TabTrigger`] items (`accessibilityRole="tablist"`).
///
/// Set `gliding: true` for a spring-gliding active indicator (pill or underline via `indicator_fit`)
/// and `hover_glide: true` for a magnetic hover highlight shared via `nativeview_primitives::glide`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TabList(
    #[prop(default)] variant: Prop<TabListVariant>,
    #[prop(default = false)] gliding: bool,
    #[prop(default = false)] hover_glide: bool,
    #[prop(default)] indicator_fit: Prop<GlideFit>,
    #[prop(default)] glide_motion: Prop<GlideMotion>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = TabsContext::try_use();
    let orientation = ctx
        .as_ref()
        .map_or(Orientation::Horizontal, TabsContext::orientation);
    let glass_sig = ctx.as_ref().map(TabsContext::glass_list);
    let floating_pill_sig = ctx.as_ref().map(TabsContext::floating_pill_list);
    let slot_list = ctx
        .as_ref()
        .map(|c| c.slots().list.clone())
        .unwrap_or_default();
    let (variant, class, nv_style) = (variant.into_copy(), class.into_copy(), nv_style.into_copy());
    let fit_copy = indicator_fit.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let is_vertical = orientation == Orientation::Vertical;
    let is_floating_pill = move || variant.get() == TabListVariant::FloatingPill;
    let is_glass = move || {
        matches!(
            variant.get(),
            TabListVariant::Glass | TabListVariant::FloatingPill
        ) || (variant.get() == TabListVariant::Surface && use_theme().prefers_glass_chrome())
    };
    if let Some(ref c) = ctx {
        c.set_gliding(gliding);
        c.set_hover_glide(hover_glide);
        let c_fill = c.clone();
        create_effect(move || {
            c_fill.set_gliding_fill(gliding && matches!(fit_copy.get(), GlideFit::Fill));
        });
    }
    if let Some(sig) = glass_sig {
        create_effect(move || {
            sig.set_if_changed(is_glass());
        });
    }
    if let Some(sig) = floating_pill_sig {
        create_effect(move || {
            sig.set_if_changed(is_floating_pill());
        });
    }
    let list_class = Prop::Derived(Box::new(move || {
        let fp = is_floating_pill();
        let props = TabsRecipeProps {
            selected: false,
            disabled: false,
            vertical: is_vertical,
            glass: is_glass() && !fp,
            floating_pill: fp,
        };
        let resolved = resolve_tabs_slots(recipe_theme, &props);
        merge_slot_and_class(resolved.list, slot_list.clone(), class.get())
    }));
    let list_style = OptProp::Derived(Box::new(move || {
        let mut base = nv_style.get();
        if is_floating_pill() {
            let mut pill = crate::parts::tabs::floating_pill_list_style(&use_theme());
            if let Some(explicit) = base {
                pill.merge(&explicit);
            }
            base = Some(pill);
        }
        base
    }));

    let mut mods = ModifierList::new();
    mods.push(crate::parts::glass_continuous_mod(is_glass));
    mods.push(
        // `aria-orientation`: assistive tech and TV spatial navigation (arrow ownership)
        // hand the matching arrows to the tabs.
        AriaProps::new()
            .role(AriaRole::TabList)
            .label(accessibility_label)
            .orientation(match orientation {
                Orientation::Horizontal => AriaOrientation::Horizontal,
                Orientation::Vertical => AriaOrientation::Vertical,
            }),
    );
    mods.push(InteractionProps::new().roving_focus_group(true));
    mods.extend_list(with);

    if gliding || hover_glide {
        let motion_copy = glide_motion.into_copy();
        let active_prop = OptTextProp::Derived(Box::new({
            let ctx = ctx.clone();
            move || {
                ctx.as_ref()
                    .map(|c| std::borrow::Cow::Owned(c.active().get()))
            }
        }));
        let active_ind: AnyView = if gliding {
            AnyView::new(
                prim_glide::Indicator::builder()
                    .source(GlideSource::Active)
                    .fit(Prop::Derived(Box::new(move || fit_copy.get())))
                    .motion(Prop::Derived(Box::new(move || motion_copy.get())))
                    .z_index(0)
                    .data_slot("tabs-active-indicator")
                    .class(move || match fit_copy.get() {
                        GlideFit::Fill if is_floating_pill() || is_glass() => {
                            tw!("rounded-full bg-surface/85 border border-border/60 shadow-xs")
                        }
                        GlideFit::Fill => tw!("rounded-md bg-card border border-border shadow-xs"),
                        _ => tw!("rounded-full bg-primary"),
                    })
                    .build(),
            )
        } else {
            AnyView::new(())
        };
        let hover_ind: AnyView = if hover_glide {
            AnyView::new(
                prim_glide::Indicator::builder()
                    .source(if gliding {
                        GlideSource::HoverExcludingActive
                    } else {
                        GlideSource::Hover
                    })
                    .fit(GlideFit::Fill)
                    .motion(Prop::Derived(Box::new(move || motion_copy.get())))
                    .z_index(0)
                    .data_slot("tabs-hover-indicator")
                    .class(move || {
                        if is_floating_pill() || is_glass() {
                            tw!("rounded-full bg-foreground/5")
                        } else {
                            tw!("rounded-md bg-foreground/5")
                        }
                    })
                    .build(),
            )
        } else {
            AnyView::new(())
        };
        // Render `prim_glide::Scope` directly as the `tabs-list` container (zero wrapper node),
        // preserving direct `tablist -> tab` ownership and caller `gap-*`/`flex-nowrap` overrides.
        AnyView::new(
            prim_glide::Scope::builder()
                .active(active_prop)
                .test_id(test_id)
                .data_slot("tabs-list")
                .class(list_class)
                .nv_style(list_style)
                .with(mods)
                .children(AnyView::new((hover_ind, active_ind, children)))
                .build(),
        )
    } else {
        AnyView::new(
            Node::new()
                .test_id(test_id)
                .data_slot("tabs-list")
                .with(mods)
                .class(list_class)
                .style_opt(list_style)
                .child(children),
        )
    }
}

/// Individual tab button (`accessibilityRole="tab"`, `aria-selected`, `aria-controls`,
/// roving `tabIndex`, and arrow/`Home`/`End` keyboard navigation).
#[component]
pub fn TabTrigger(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = TabsContext::try_use();
    let (disabled, class, recipe_theme) = (disabled.into_copy(), class.into_copy(), try_use_recipe_theme());
    let is_vertical = ctx.as_ref().is_some_and(|c| c.orientation() == Orientation::Vertical);
    let slot_trigger = ctx.as_ref().map(|c| c.slots().trigger.clone()).unwrap_or_default();
    let slot_trigger_label = ctx.as_ref().map(|c| c.slots().trigger_label.clone()).unwrap_or_default();

    let register_mod = ctx.as_ref().map(|c| {
        let (c_reg, v_reg, dis_reg) = (c.clone(), value.clone(), disabled);
        table_fn(move |_tx, node| {
            c_reg.register_node_with_disabled(node, v_reg, dis_reg);
            let c_drop = c_reg;
            on_cleanup(move || c_drop.unregister_node(node));
        })
    });

    let controls_id = ctx.as_ref().is_none_or(TabsContext::has_panels).then(|| {
        ctx.as_ref()
            .map(|c| c.panel_id(&value))
            .unwrap_or_else(|| format!("tabs-panel-{value}"))
    });
    let tab_id_default = ctx
        .as_ref()
        .map(|c| c.tab_id(&value))
        .unwrap_or_else(|| format!("tabs-tab-{value}"));
    let resolved_test_id = untrack(|| test_id.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| tab_id_default.clone());

    let ctx_sel = ctx.clone();
    let val_sel = value.clone();
    let is_selected = move || {
        ctx_sel
            .as_ref()
            .is_some_and(|c| c.active().get() == val_sel)
    };

    let is_sel_aria = is_selected.clone();
    let ctx_tab = ctx.clone();
    let val_tab = value.clone();
    let is_tab_stop =
        move || !disabled.get() && ctx_tab.as_ref().is_some_and(|c| c.is_tab_stop(&val_tab));
    let is_sel_style = is_selected.clone();
    let is_sel_glass = is_selected.clone();
    let is_sel_text = is_selected;

    let glass_sig_trigger = ctx.as_ref().map(|c| c.glass_list());
    let glass_sig_label = glass_sig_trigger;
    let floating_pill_sig_cls = ctx.as_ref().map(|c| c.floating_pill_list());
    let floating_pill_sig_label = floating_pill_sig_cls;
    let floating_pill_sig_style = floating_pill_sig_cls;
    let nv_style = nv_style.into_copy();

    let in_glide_scope = prim_glide::use_glide_group().is_some();
    let needs_glide_target = in_glide_scope
        || untrack(|| {
            ctx.as_ref()
                .is_some_and(|c| c.is_gliding() || c.is_hover_glide())
        });

    let ctx_press = ctx.clone();
    let val_press = value.clone();
    let ctx_cls = ctx.clone();
    let ctx_st = ctx.clone();
    let ctx_key = ctx.clone();
    let val_key = value;

    let mut mods = if needs_glide_target {
        glide_target_mod(
            val_key.clone(),
            Prop::Derived(Box::new(move || disabled.get())),
        )
    } else {
        ModifierList::new()
    };
    if let Some(reg) = register_mod {
        mods.push(reg);
    }
    mods.push(WhenModifier::new(
        move || !disabled.get(),
        move || {
            let ctx_key = ctx_key.clone();
            let val_key = val_key.clone();
            TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    let ev = cx.event();
                    if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                        return;
                    }
                    let key = ev.key().to_owned();
                    if let Some(ref c) = ctx_key {
                        match key.as_str() {
                            k @ ("Enter" | " " | "Space")
                                if !ev.repeat()
                                    && (k == "Enter" || !ev.shift())
                                    && !untrack(|| disabled.get()) =>
                            {
                                cx.prevent_default();
                                cx.stop_propagation();
                                c.select(val_key.clone());
                            }
                            _ => {
                                if c.navigate_key(cx.store(), cx.current_target(), &key) {
                                    cx.prevent_default();
                                    cx.stop_propagation();
                                }
                            }
                        }
                    }
                }),
            }
        },
    ));
    mods.extend_list(with);

    let trigger_class = Prop::Derived(Box::new(move || {
        let gliding = ctx_cls.as_ref().is_some_and(TabsContext::is_gliding);
        let hover_glide = ctx_cls.as_ref().is_some_and(TabsContext::is_hover_glide);
        let props = TabsRecipeProps {
            // When `TabList(gliding: true)` owns the active indicator, suppress static selected
            // border/background on the trigger itself so indicators never double-stack.
            selected: if gliding { false } else { is_sel_style() },
            disabled: disabled.get(),
            vertical: is_vertical,
            glass: false,
            floating_pill: floating_pill_sig_cls.is_some_and(|s| s.get()),
        };
        let resolved = resolve_tabs_slots(recipe_theme, &props);
        let mut base = resolved.trigger;
        if gliding {
            base = base.merge(tw!("bg-transparent border-transparent"));
        }
        if hover_glide {
            base = base.merge(tw!("hover:bg-transparent"));
        }
        merge_slot_and_class(base, slot_trigger.clone(), class.get())
    }));

    let ctx_lbl = ctx.clone();
    let inner = Node::new()
        .data_slot("tabs-trigger-label")
        .class(move || {
            let fp = floating_pill_sig_label.is_some_and(|s| s.get());
            let selected = is_sel_text();
            let props = TabsRecipeProps {
                selected,
                disabled: disabled.get(),
                vertical: is_vertical,
                glass: glass_sig_label.is_some_and(|s| s.get()) && !fp,
                floating_pill: fp,
            };
            let resolved = resolve_tabs_slots(recipe_theme, &props);
            let mut label_cls = resolved.trigger_label;
            if selected && ctx_lbl.as_ref().is_some_and(TabsContext::is_gliding_fill) {
                label_cls = label_cls.merge(tw!("font-semibold text-foreground"));
            }
            label_cls.merge(slot_trigger_label.clone())
        })
        .child(children);

    let trigger_style = OptProp::Derived(Box::new(move || {
        let gliding = ctx_st.as_ref().is_some_and(TabsContext::is_gliding);
        let hover_glide = ctx_st.as_ref().is_some_and(TabsContext::is_hover_glide);
        let on_floating_pill = !gliding && floating_pill_sig_style.is_some_and(|s| s.get());
        let on_glass = !gliding && !on_floating_pill && glass_sig_trigger.is_some_and(|s| s.get());
        let selected = is_sel_glass();
        let mut base = nv_style.get();
        if gliding || hover_glide || in_glide_scope {
            let mut layer = TypedStyle::new().position_relative().z_index(1);
            if let Some(ref explicit) = base {
                layer.merge(explicit);
            }
            base = Some(layer);
        }
        if on_floating_pill {
            let mut pill_s =
                crate::parts::tabs::floating_pill_trigger_style(&use_theme(), selected);
            if let Some(explicit) = base {
                pill_s.merge(&explicit);
            }
            base = Some(pill_s);
        } else if on_glass {
            let theme = use_theme();
            let mut glass_s = if selected {
                let pill_bg = if theme.is_dark() {
                    theme.surface.overlay.with_alpha(68)
                } else {
                    theme.surface.overlay.with_alpha(192)
                };
                let pill_border = theme.border.strong.with_alpha(120);
                TypedStyle::new()
                    .bg(pill_bg)
                    .border(1.0, pill_border)
                    .radius(999.0)
            } else {
                TypedStyle::new()
                    .bg(nativeview_abi::ColorRgba::TRANSPARENT)
                    .border(1.0, nativeview_abi::ColorRgba::TRANSPARENT)
                    .radius(999.0)
            };
            if let Some(explicit) = base {
                glass_s.merge(&explicit);
            }
            base = Some(glass_s);
        }
        base
    }));

    let mut pressable = Pressable::builder()
        .id(tab_id_default)
        .test_id(resolved_test_id)
        .data_slot("tabs-trigger")
        .class(trigger_class)
        .aria_role(AriaRole::Tab)
        .aria_selected(OptProp::Derived(Box::new(move || {
            Some(if is_sel_aria() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        })))
        .disabled(disabled)
        .tab_index(OptProp::Derived(Box::new(move || {
            Some(if is_tab_stop() { 0i16 } else { -1i16 })
        })))
        .activation_keys(PressActivationKeys::None)
        .nv_style(trigger_style)
        .with(mods)
        .children(inner);

    if let Some(cid) = controls_id {
        pressable = pressable.aria_controls(cid);
    }

    if let Some(c) = ctx_press {
        pressable = pressable.on_press(move |()| {
            if !untrack(|| disabled.get()) {
                c.select(val_press.clone());
            }
        });
    }

    pressable.build()
}

/// Content panel paired with a [`TabTrigger`] (`accessibilityRole="tabpanel"`, `aria-labelledby`).
#[component]
pub fn TabPanel(
    #[prop(into)] value: String,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = TabsContext::try_use();
    let labelled_by = ctx
        .as_ref()
        .map(|c| c.tab_id(&value))
        .unwrap_or_else(|| format!("tabs-tab-{value}"));
    let canonical_panel_id = ctx
        .as_ref()
        .map(|c| c.panel_id(&value))
        .unwrap_or_else(|| format!("tabs-panel-{value}"));
    let panel_id = untrack(|| test_id.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| canonical_panel_id.clone());
    let is_vertical = ctx
        .as_ref()
        .is_some_and(|c| c.orientation() == Orientation::Vertical);
    let slot_panel = ctx
        .as_ref()
        .map(|c| c.slots().panel.clone())
        .unwrap_or_default();
    let (class, nv_style, recipe_theme) = (
        class.into_copy(),
        nv_style.into_copy(),
        try_use_recipe_theme(),
    );
    let (ctx_scroll, panel_val) = (ctx.clone(), value.clone());
    let is_active = Prop::Derived(Box::new(move || {
        ctx.as_ref().is_some_and(|c| c.active().get() == value)
    }));

    Show::new(is_active, move || {
        let (children, sp) = (children.clone(), slot_panel.clone());
        let mut node = Node::new()
            .debug_id(canonical_panel_id.clone())
            .test_id(panel_id.clone())
            .data_slot("tabs-panel")
            .aria(
                AriaProps::new()
                    .role(AriaRole::TabPanel)
                    .labelled_by(labelled_by.clone()),
            )
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .class(move || {
                let props = TabsRecipeProps {
                    selected: true,
                    disabled: false,
                    vertical: is_vertical,
                    glass: false,
                    floating_pill: false,
                };
                let resolved = resolve_tabs_slots(recipe_theme, &props);
                merge_slot_and_class(resolved.panel, sp.clone(), class.get())
            })
            .style_opt(OptProp::Derived(Box::new(move || nv_style.get())));
        if let Some(c) = ctx_scroll.clone() {
            let pv = panel_val.clone();
            let mount_seq = untrack(|| c.reselect_seq().get());
            node = node.with(table_effect(
                move || (c.reselect_seq().get(), c.reselect_value().get()),
                move |tx, id, (seq, rval)| {
                    if *seq > 0 && *seq != mount_seq && rval.as_deref() == Some(pv.as_str()) {
                        tx.edit::<Scroll>(id)
                            .requested_scroll_y(Some(0.0))
                            .requested_scroll_seq(*seq);
                    }
                },
            ));
        }
        node.child(children.call())
    })
}

#[cfg(test)]
#[path = "tabs_tests.rs"]
mod tests;
