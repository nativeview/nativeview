//! Individual tab button ([`TabTrigger`]) with WAI-ARIA tab semantics and roving keyboard navigation.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_primitives::glide::{self as prim_glide, glide_target_mod};
use nativeview_reactive::{on_cleanup, untrack};
use nativeview_style::{StyleSpec, TypedStyle, tw};
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, TypedEventModifier, View,
    WhenModifier, component, table_fn,
};

use crate::components::layout::tabs::resolve_tabs_slots;
use crate::components::actions::{PressActivationKeys, Pressable};
use crate::focus::Orientation;
use crate::parts::TabsContext;
use crate::recipes::{TabsRecipeProps, merge_slot_and_class, try_use_recipe_theme};
use crate::theme::use_theme;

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
    let (disabled, class, recipe_theme) = (
        disabled.into_copy(),
        class.into_copy(),
        try_use_recipe_theme(),
    );
    let is_vertical = ctx
        .as_ref()
        .is_some_and(|c| c.orientation() == Orientation::Vertical);
    let slot_trigger = ctx
        .as_ref()
        .map(|c| c.slots().trigger.clone())
        .unwrap_or_default();
    let slot_trigger_label = ctx
        .as_ref()
        .map(|c| c.slots().trigger_label.clone())
        .unwrap_or_default();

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
        let scrollable = ctx_cls.as_ref().is_some_and(TabsContext::is_scrollable);
        let props = TabsRecipeProps {
            selected: if gliding { false } else { is_sel_style() },
            disabled: disabled.get(),
            vertical: is_vertical,
            glass: false,
            floating_pill: floating_pill_sig_cls.is_some_and(|s| s.get()),
            scrollable,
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
            let scrollable = ctx_lbl.as_ref().is_some_and(TabsContext::is_scrollable);
            let props = TabsRecipeProps {
                selected,
                disabled: disabled.get(),
                vertical: is_vertical,
                glass: glass_sig_label.is_some_and(|s| s.get()) && !fp,
                floating_pill: fp,
                scrollable,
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
