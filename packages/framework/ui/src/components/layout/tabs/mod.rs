//! Accessible Tabs compound component: [`TabsRoot`], [`TabList`], [`TabTrigger`], and [`TabPanel`].
//!
//! Emits WAI-ARIA `tablist`/`tab`/`tabpanel`, `aria-selected`, `aria-controls`,
//! `aria-labelledby`, and roving `tabIndex` with keyboard arrow/`Home`/`End` navigation
//! powered by [`RovingFocus`].

/// Content panel subcomponent (`TabPanel`) paired with [`TabTrigger`].
pub mod panel;
/// Individual tab trigger subcomponent (`TabTrigger`).
pub mod trigger;

use nativeview_primitives::ScrollAffordance;
use nativeview_primitives::glide::{self as prim_glide, GlideFit, GlideMotion, GlideSource};
use nativeview_reactive::{Callback, LocalSignal, create_effect, untrack};
use nativeview_style::{StyleSpec, TypedStyle, tw};
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, OverscrollBehavior, Scroll, ScrollAxes, Scrollbars,
};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, ScrollProps, View,
    WhenModifier, WhenTableModifier, component, use_controlled_signal, use_node_ref,
};

use crate::components::interactive::{InteractionProps, use_instance_id};
use crate::focus::Orientation;
use crate::recipes::{
    TabsRecipe, TabsRecipeProps, TabsSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::use_theme;

pub use crate::parts::{TabListVariant, TabsContext};
pub use panel::TabPanel;
pub use trigger::TabTrigger;

/// Resolves [`TabsSlots`] against the active ambient [`crate::recipes::RecipeTheme`] (or the
/// default [`TabsRecipe`] when no theme provider is mounted).
#[must_use]
pub fn resolve_tabs_slots(
    recipe_theme: Option<LocalSignal<crate::recipes::RecipeTheme>>,
    props: &TabsRecipeProps,
) -> TabsSlots {
    use nativeview_style::SlotRecipe as _;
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
            scrollable: false,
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
/// Set `scrollable: true` for a single-line overflowing tab bar with hidden scrollbars, fading
/// scroll edges (`20.0` logical px by default, customizable via `fading_edge_length`), overscroll
/// containment, and desktop wheel/drag affordances. Set `gliding: true` for a spring-gliding
/// active indicator (pill or underline via `indicator_fit`) and `hover_glide: true` for a
/// magnetic hover highlight shared via `nativeview_primitives::glide`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TabList(
    #[prop(default)] variant: Prop<TabListVariant>,
    #[prop(default = false)] scrollable: Prop<bool>,
    #[prop(default)] fading_edge_length: OptProp<f32>,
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
    let static_non_scrollable = matches!(scrollable, Prop::Static(false));
    let (variant, scrollable_copy, fade_copy, class, nv_style) = (
        variant.into_copy(),
        scrollable.into_copy(),
        fading_edge_length.into_copy(),
        class.into_copy(),
        nv_style.into_copy(),
    );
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
    let resolved_fade = move || {
        let raw = fade_copy
            .get()
            .unwrap_or(if scrollable_copy.get() { 20.0 } else { 0.0 });
        if raw.is_finite() { raw.max(0.0) } else { 0.0 }
    };
    if let Some(ref c) = ctx {
        c.set_gliding(gliding);
        c.set_hover_glide(hover_glide);
        let c_fill = c.clone();
        create_effect(move || {
            c_fill.set_gliding_fill(gliding && matches!(fit_copy.get(), GlideFit::Fill));
        });
        let c_scroll = c.clone();
        create_effect(move || {
            c_scroll.set_scrollable(scrollable_copy.get());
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
    let chrome_class = Prop::Derived(Box::new({
        let slot_list = slot_list.clone();
        move || {
            let fp = is_floating_pill();
            let props = TabsRecipeProps {
                selected: false,
                disabled: false,
                vertical: is_vertical,
                glass: is_glass() && !fp,
                floating_pill: fp,
                scrollable: scrollable_copy.get(),
            };
            let resolved = resolve_tabs_slots(recipe_theme, &props);
            let merged = merge_slot_and_class(resolved.list, slot_list.clone(), class.get());
            if static_non_scrollable {
                merged
            } else {
                // Keep outer chrome (border, bg, radius, shadow, outer sizing) unmasked while
                // moving padding/gap/alignment onto the inner `tabs-list` viewport.
                merged
                    .split_scroll_chrome_and_viewport()
                    .0
                    .merge(tw!("overflow-hidden"))
            }
        }
    }));
    let viewport_class = Prop::Derived(Box::new(move || {
        let fp = is_floating_pill();
        let sc = scrollable_copy.get();
        let props = TabsRecipeProps {
            selected: false,
            disabled: false,
            vertical: is_vertical,
            glass: is_glass() && !fp,
            floating_pill: fp,
            scrollable: sc,
        };
        let resolved = resolve_tabs_slots(recipe_theme, &props);
        let (_, inner_layout) = merge_slot_and_class(resolved.list, slot_list.clone(), class.get())
            .split_scroll_chrome_and_viewport();
        let base = if is_vertical {
            tw!("flex flex-col flex-nowrap flex-1 w-full min-w-0 min-h-0 max-h-full bg-transparent border-0")
        } else if sc {
            tw!("flex flex-row flex-nowrap flex-1 w-full min-w-0 bg-transparent border-0")
        } else {
            tw!("flex flex-row flex-wrap flex-1 w-full min-w-0 bg-transparent border-0")
        };
        base.merge(inner_layout)
    }));
    let chrome_style = OptProp::Derived(Box::new(move || {
        let mut base = nv_style.get().map(|s| {
            if static_non_scrollable {
                s
            } else {
                s.split_scroll_chrome_and_viewport().0
            }
        });
        if is_floating_pill() {
            let mut pill = crate::parts::tabs::floating_pill_list_style(&use_theme());
            if let Some(explicit) = base {
                pill.merge(&explicit);
            }
            base = Some(pill);
        }
        base
    }));
    let viewport_style = OptProp::Derived(Box::new(move || {
        nv_style.get().map(|s| s.split_scroll_chrome_and_viewport().1)
    }));

    let scroll_axes = match orientation {
        Orientation::Horizontal => ScrollAxes::Horizontal,
        Orientation::Vertical => ScrollAxes::Vertical,
    };
    let mut mods = ModifierList::new();
    if static_non_scrollable {
        mods.push(crate::parts::glass_continuous_mod(is_glass));
    }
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
    mods.push(WhenTableModifier::<Scroll, _, _>::new(
        move || scrollable_copy.get(),
        move || {
            let mut sp = ScrollProps::new()
                .axes(scroll_axes)
                .scrollbars(Scrollbars::Never)
                .overscroll_behavior_x(if scroll_axes == ScrollAxes::Horizontal {
                    OverscrollBehavior::Contain
                } else {
                    OverscrollBehavior::Auto
                })
                .overscroll_behavior_y(if scroll_axes == ScrollAxes::Vertical {
                    OverscrollBehavior::Contain
                } else {
                    OverscrollBehavior::Auto
                })
                .fading_edge_length(Prop::Derived(Box::new(resolved_fade)));
            if scroll_axes == ScrollAxes::Horizontal {
                sp = sp
                    .scroll_padding_left(Prop::Derived(Box::new(resolved_fade)))
                    .scroll_padding_right(Prop::Derived(Box::new(resolved_fade)));
            } else {
                sp = sp
                    .scroll_padding_top(Prop::Derived(Box::new(resolved_fade)))
                    .scroll_padding_bottom(Prop::Derived(Box::new(resolved_fade)));
            }
            sp
        },
    ));
    if orientation == Orientation::Horizontal {
        mods.push(WhenModifier::new(
            move || scrollable_copy.get(),
            ScrollAffordance::horizontal,
        ));
    }
    mods.extend_list(with);

    let (inner_class, inner_style, outer_chrome) = if static_non_scrollable {
        (chrome_class, chrome_style, None)
    } else {
        (viewport_class, viewport_style, Some((chrome_class, chrome_style)))
    };

    let list_inner: AnyView = if gliding || hover_glide {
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
        // Render `prim_glide::Scope` directly as the `tabs-list` container, preserving direct
        // `tablist -> tab` ownership and anchor scoping.
        AnyView::new(
            prim_glide::Scope::builder()
                .active(active_prop)
                .test_id(test_id)
                .data_slot("tabs-list")
                .class(inner_class)
                .nv_style(inner_style)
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
                .class(inner_class)
                .style_opt(inner_style)
                .child(children),
        )
    };

    if let Some((chrome_class, chrome_style)) = outer_chrome {
        // Unmasked outer chrome wrapper keeps borders, fills, shadows, and Liquid Glass crisp
        // while only the inner scrolling `tabs-list` viewport fades its overflowing tab items.
        AnyView::new(
            Node::new()
                .data_slot("tabs-list-frame")
                .with(crate::parts::glass_continuous_mod(is_glass))
                .class(chrome_class)
                .style_opt(chrome_style)
                .child(list_inner),
        )
    } else {
        list_inner
    }
}

#[cfg(test)]
mod tests;
