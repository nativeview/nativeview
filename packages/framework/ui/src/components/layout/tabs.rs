//! Accessible Tabs compound component: [`TabsRoot`], [`TabList`], [`TabTrigger`], and [`TabPanel`].
//!
//! Emits WAI-ARIA `tablist`/`tab`/`tabpanel`, `aria-selected`, `aria-controls`,
//! `aria-labelledby`, and roving `tabIndex` with keyboard arrow/`Home`/`End` navigation
//! powered by [`RovingFocus`].

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_engine::is_subtree_disabled;
use nativeview_reactive::{
    on_cleanup, provide_context, try_use_context, untrack, Callback,
};
use nativeview_store::{NodeId, NodeStore, MAX_TREE_DEPTH};
use nativeview_style::TypedStyle;
use nativeview_tables::semantics::{resolve_effective_visibility_hidden, StaticSemanticOracle};
use nativeview_tables::tables::{
    Accessibility, AriaOrientation, AriaRole, AriaTriState, Display, FlexWrap, Interaction, Layout,
    TextAlign, Visibility, Visual,
};
use nativeview_view::{
    component, table_fn, use_controlled_signal, use_node_ref, AnyView, AriaProps, ChildrenFn,
    ControlledSignal, ModifierList, Node, NodeRef, OptProp, OptTextProp, Prop, Show,
    TypedEventModifier, View, WhenModifier,
};

use crate::components::actions::{PressActivationKeys, Pressable};
use crate::components::interactive::{use_instance_id, with_pressable_states, InteractionProps};
use crate::components::roles::{tab_colors, ControlColors};
use crate::focus::{FocusableEntry, Orientation, RovingFocus};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

#[derive(Clone)]
struct TabsContext {
    active: ControlledSignal<String>,
    /// Live mounted [`TabTrigger`] nodes mapped to their tab `value`. Order and disabled state are
    /// derived strictly from the live [`NodeStore`] subtree at key-navigation time, so keyed
    /// [`nativeview_view::For`] reorders, middle insertions, and unmounts stay consistent with
    /// document order without a render-order roster.
    tabs: Rc<RefCell<HashMap<NodeId, String>>>,
    root_node: NodeRef,
    orientation: Orientation,
    id_prefix: String,
}

impl TabsContext {
    fn register_node(&self, node: NodeId, value: String) {
        self.tabs.borrow_mut().insert(node, value);
    }

    fn unregister_node(&self, node: NodeId) {
        self.tabs.borrow_mut().remove(&node);
    }

    fn select(&self, next: String) {
        if untrack(|| self.active.get()) != next {
            self.active.set(next);
        }
    }

    /// Collects live, visible [`TabTrigger`] entries owned by this `TabsContext` in exact pre-order
    /// [`NodeStore`] tree order under the enclosing `tablist` (or `TabsRoot` fallback).
    fn collect_live_tabs(&self, store: &NodeStore, from: NodeId) -> Vec<FocusableEntry> {
        let root_bound = self.root_node.get().filter(|&id| store.is_live(id));
        let mut scope_root = None;
        if root_bound != Some(from) {
            let mut cur = store.parent(from);
            for _ in 0..MAX_TREE_DEPTH {
                let Some(p) = cur else {
                    break;
                };
                if store
                    .try_row::<Accessibility>(p)
                    .and_then(|a| a.role())
                    == Some(AriaRole::TabList)
                {
                    scope_root = Some(p);
                    break;
                }
                if root_bound == Some(p) {
                    break;
                }
                let next = store.parent(p);
                if next == Some(p) {
                    break;
                }
                cur = next;
            }
        }
        let root = scope_root.or(root_bound).unwrap_or(from);

        let tabs = self.tabs.borrow();
        let mut items = Vec::with_capacity(tabs.len());
        let mut stack = Vec::with_capacity(16);
        if store.is_live(root) && store.is_connected(root) {
            let parent_hidden = store
                .parent(root)
                .filter(|&p| p != root)
                .is_some_and(|p| resolve_effective_visibility_hidden(store, &StaticSemanticOracle, p));
            stack.push((root, parent_hidden));
        }
        while let Some((node, parent_hidden)) = stack.pop() {
            if !store.is_live(node)
                || store
                    .try_row::<Layout>(node)
                    .is_some_and(|l| l.display() == Display::None)
            {
                continue;
            }
            let node_hidden = match store
                .try_row::<Visual>(node)
                .map_or(Visibility::Inherit, |v| v.visibility())
            {
                Visibility::Hidden => true,
                Visibility::Visible => false,
                Visibility::Inherit => parent_hidden,
            };
            if let Some(val) = tabs.get(&node) {
                if !node_hidden {
                    items.push(FocusableEntry::disabled(
                        val.clone(),
                        is_subtree_disabled(store, node),
                    ));
                }
                continue;
            }
            let children = store.children(node);
            for &child in children.iter().rev() {
                stack.push((child, node_hidden));
            }
        }
        items
    }

    fn navigate_key(&self, store: &NodeStore, current_node: NodeId, key: &str) -> bool {
        let items = self.collect_live_tabs(store, current_node);
        let mut roving = RovingFocus::with_items(self.orientation, items);
        let cur = untrack(|| self.active.get());
        let _ = roving.set_active_id(&cur);
        if let Some(next_idx) = roving.handle_key(key)
            && let Some(entry) = roving.items().get(next_idx)
        {
            self.select(entry.id.clone());
            true
        } else {
            false
        }
    }

    fn tab_id(&self, value: &str) -> String {
        format!("{}-tab-{value}", self.id_prefix)
    }

    fn panel_id(&self, value: &str) -> String {
        format!("{}-panel-{value}", self.id_prefix)
    }
}

/// Root provider for a tabbed interface.
#[component]
pub fn TabsRoot(
    #[prop(default)] value: OptTextProp,
    #[prop(default, into)] default_value: String,
    #[prop(default)] orientation: Orientation,
    #[prop(optional, strip_option, into)] id_prefix: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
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

    let root_node = use_node_ref();
    let ctx = TabsContext {
        active,
        tabs: Rc::new(RefCell::new(HashMap::default())),
        root_node,
        orientation,
        id_prefix: prefix,
    };
    provide_context(ctx);

    let nv_style = nv_style.into_copy();

    Node::new()
        .node_ref(root_node)
        .test_id(test_id)
        .with(with)
        .style(move || {
            TypedStyle::new()
                .flex_direction(match orientation {
                    Orientation::Horizontal => FlexDirection::Column,
                    Orientation::Vertical => FlexDirection::Row,
                })
                .gap(8.0)
                .width_pct(100.0)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// Container for [`TabTrigger`] items (`accessibilityRole="tablist"`).
#[component]
pub fn TabList(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let orientation = try_use_context::<TabsContext>()
        .map(|c| c.orientation)
        .unwrap_or(Orientation::Horizontal);
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .aria(
            // `aria-orientation`: assistive tech and TV spatial navigation (arrow ownership)
            // hand the matching arrows to the tabs.
            AriaProps::new()
                .role(AriaRole::TabList)
                .label(accessibility_label)
                .orientation(match orientation {
                    Orientation::Horizontal => AriaOrientation::Horizontal,
                    Orientation::Vertical => AriaOrientation::Vertical,
                }),
        )
        .with(InteractionProps::new().roving_focus_group(true))
        .style(move || {
            let theme = use_theme();
            let mut list_style = TypedStyle::new()
                .flex_direction(match orientation {
                    Orientation::Horizontal => FlexDirection::Row,
                    Orientation::Vertical => FlexDirection::Column,
                })
                .min_width_px(0.0)
                .gap(theme.spacing.xs)
                .padding(theme.spacing.xs)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.subtle,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                });
            if orientation == Orientation::Horizontal {
                list_style = list_style.flex_wrap(FlexWrap::Wrap).width_pct(100.0);
            }
            list_style.merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// Individual tab button (`accessibilityRole="tab"`, `aria-selected`, `aria-controls`,
/// roving `tabIndex`, and arrow/`Home`/`End` keyboard navigation).
#[component]
pub fn TabTrigger(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<TabsContext>();
    let disabled = disabled.into_copy();
    let nv_style = nv_style.into_copy();

    let register_mod = ctx.as_ref().map(|c| {
        let c_reg = c.clone();
        let v_reg = value.clone();
        table_fn(move |_tx, node| {
            c_reg.register_node(node, v_reg);
            let c_drop = c_reg;
            on_cleanup(move || {
                c_drop.unregister_node(node);
            });
        })
    });

    let controls_id = ctx
        .as_ref()
        .map(|c| c.panel_id(&value))
        .unwrap_or_else(|| format!("tabs-panel-{value}"));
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
            .is_some_and(|c| c.active.get() == val_sel)
    };

    let is_sel_aria = is_selected.clone();
    let is_sel_tab = is_selected.clone();
    let is_sel_style = is_selected.clone();
    let is_sel_text = is_selected;

    let ctx_press = ctx.clone();
    let val_press = value.clone();
    let ctx_key = ctx;
    let val_key = value;

    let mut mods = ModifierList::new();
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
                                cx.stop_propagation();
                                c.select(val_key.clone());
                            }
                            _ => {
                                if c.navigate_key(cx.store(), cx.current_target(), &key) {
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

    let tab_style = move || {
        let theme = use_theme();
        let sel = is_sel_style();
        let dis = disabled.get();
        let ControlColors {
            bg,
            border_width: bw,
            border: bc,
            ..
        } = tab_colors(&theme, sel, false);

        with_pressable_states(
            TypedStyle::new()
                .min_width_px(0.0)
                .min_height_px(theme.scaled_control_px(34.0))
                .padding_xy(theme.spacing.md, theme.spacing.sm)
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .surface(TypedSurfaceStyle {
                    background: bg,
                    border_width: bw,
                    border_color: bc,
                    border_radius: theme.radius.sm,
                    opacity: if dis { 0.45 } else { 1.0 },
                    box_shadow: None,
                }),
            &theme,
            bg,
            dis,
        )
        .merge_opt(nv_style.get().as_ref())
    };

    let inner = Node::new()
        .style(move || {
            let theme = use_theme();
            let sel = is_sel_text();
            let ControlColors { fg, .. } = tab_colors(&theme, sel, false);
            TypedStyle::new()
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .line_height_ratio(theme.typography.ui.line_height)
                .text_style(TypedTextStyle {
                    color: fg,
                    font_size: theme.typography.ui.size,
                    font_weight: if sel { 600 } else { 500 },
                    text_align: TextAlign::Center,
                    opacity: 1.0,
                })
        })
        .child(children);

    let mut pressable = Pressable::builder()
        .id(tab_id_default)
        .test_id(resolved_test_id)
        .aria_role(AriaRole::Tab)
        .aria_selected(OptProp::Derived(Box::new(move || {
            Some(if is_sel_aria() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        })))
        .aria_controls(controls_id)
        .disabled(disabled)
        .tab_index(OptProp::Derived(Box::new(move || {
            Some(if is_sel_tab() && !disabled.get() {
                0i16
            } else {
                -1i16
            })
        })))
        .activation_keys(PressActivationKeys::None)
        .nv_style(OptProp::Derived(Box::new(move || Some(tab_style()))))
        .with(mods)
        .children(inner);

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
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<TabsContext>();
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
    let nv_style = nv_style.into_copy();

    let is_active = Prop::Derived(Box::new(move || {
        ctx.as_ref().is_some_and(|c| c.active.get() == value)
    }));

    Show::new(is_active, move || {
        let children = children.clone();
        Node::new()
            .debug_id(canonical_panel_id.clone())
            .test_id(panel_id.clone())
            .aria(
                AriaProps::new()
                    .role(AriaRole::TabPanel)
                    .labelled_by(labelled_by.clone()),
            )
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_col()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .padding(theme.spacing.md)
                    .gap(theme.spacing.sm)
                    .surface(TypedSurfaceStyle {
                        background: theme.surface.base,
                        border_width: 1.0,
                        border_color: theme.border.default,
                        border_radius: theme.radius.md,
                        opacity: 1.0,
                        box_shadow: None,
                    })
                    .merge_opt(nv_style.get().as_ref())
            })
            .child(children.call())
    })
}
