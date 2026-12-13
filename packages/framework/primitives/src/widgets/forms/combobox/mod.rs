//! Unstyled compound Combobox / Autocomplete primitive (`combobox::{Root, Input, Trigger, Content,
//! Item, Empty, ComboboxState, ComboboxOption, ComboboxAction, ListOption,
//! default_combobox_filter, use_combobox_query, use_combobox_state}`).

#[cfg(all(feature = "button", feature = "text-input"))]
mod items;
mod state;

#[cfg(all(feature = "button", feature = "text-input"))]
use std::borrow::Cow;
#[cfg(all(feature = "button", feature = "text-input"))]
use std::cell::RefCell;
#[cfg(all(feature = "button", feature = "text-input"))]
use std::collections::BTreeMap;
#[cfg(all(feature = "button", feature = "text-input"))]
use std::rc::Rc;

#[cfg(all(feature = "button", feature = "text-input"))]
use nativeview_abi::InteractionEvent;
#[cfg(all(feature = "button", feature = "text-input"))]
use nativeview_reactive::{
    create_effect, provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal,
    StoredValue,
};
#[cfg(all(feature = "button", feature = "text-input"))]
use nativeview_style::{StyleSpec, TypedStyle};
#[cfg(all(feature = "button", feature = "text-input"))]
use nativeview_tables::tables::{
    AriaAutoComplete, AriaHasPopup, AriaRole, AriaTriState, Interaction, OverlayLayer,
};
#[cfg(all(feature = "button", feature = "text-input"))]
use nativeview_text_input::{TextInput as TextInputTable, TextInputEvent, TextInputValue};
#[cfg(all(feature = "button", feature = "text-input"))]
use nativeview_view::{
    component, table_effect, table_fn, table_value, use_controlled_signal, AnyModifier, AnyView,
    AriaProps, ChildrenFn, ControlledSignal, LeafNode, ModifierList, Node, OptProp, OptTextProp,
    Prop, Show, View,
};

#[cfg(all(feature = "button", feature = "text-input"))]
use crate::id::use_instance_id;
#[cfg(all(feature = "button", feature = "text-input"))]
use crate::overlay::{overlay_modifiers, use_close_latch, with_overlay_close, CloseLatch};
#[cfg(all(feature = "button", feature = "text-input"))]
use crate::pressable::Pressable;

#[cfg(all(feature = "button", feature = "text-input"))]
pub use items::{Empty, Item};
pub use state::{
    default_combobox_filter, ComboboxAction, ComboboxOption, ComboboxState, ListOption,
};

#[cfg(all(feature = "button", feature = "text-input"))]
#[derive(Clone)]
pub(super) struct ComboboxContext {
    pub(super) state: LocalSignal<ComboboxState>,
    value_gen: LocalSignal<u32>,
    pub(super) label_cache: Rc<RefCell<BTreeMap<String, String>>>,
    pub(super) value: ControlledSignal<Option<String>>,
    open: ControlledSignal<bool>,
    latch: CloseLatch,
    pub(super) disabled: CopyProp<bool>,
    pub(super) base_id: String,
    content_id: String,
    highlight_last_on_open: StoredValue<bool>,
}

#[cfg(all(feature = "button", feature = "text-input"))]
impl ComboboxContext {
    fn bump_value_gen(&self) {
        let next = untrack(|| self.value_gen.get()).wrapping_add(1);
        self.value_gen.set(next);
    }

    fn set_open(&self, next: bool) {
        if next {
            self.state.with_mut(ComboboxState::open);
            if !untrack(|| self.open.get()) {
                self.open.set(true);
            }
        } else {
            self.highlight_last_on_open.set(false);
            self.state.with_mut(ComboboxState::close);
            let s = self.open.clone();
            let _ = self.latch.close(move || s.set(false));
        }
    }

    pub(super) fn select(&self, val: String, label: Option<String>) {
        if let Some(ref lbl) = label {
            self.label_cache.borrow_mut().insert(val.clone(), lbl.clone());
        }
        let act = self.state.with_mut(|s| s.select_value(&val));
        if matches!(act, ComboboxAction::None) {
            let display = label
                .or_else(|| self.label_cache.borrow().get(&val).cloned())
                .unwrap_or_else(|| val.clone());
            self.state.with_mut(|s| {
                s.set_selected(vec![val.clone()]);
                s.set_filtering_active(false);
                s.set_query_only(display);
                s.close();
            });
        }
        self.bump_value_gen();
        self.value.set(Some(val));
        self.set_open(false);
    }
}

/// Reads the live filter query string inside a [`Root`] combobox.
#[cfg(all(feature = "button", feature = "text-input"))]
#[inline]
pub fn use_combobox_query() -> String {
    try_use_context::<ComboboxContext>().map_or_default(|c| c.state.with(|s| s.query().to_owned()))
}

/// Returns the reactive [`ComboboxState`] signal of the enclosing [`Root`] combobox, if mounted.
#[cfg(all(feature = "button", feature = "text-input"))]
#[inline]
pub fn use_combobox_state() -> Option<LocalSignal<ComboboxState>> {
    try_use_context::<ComboboxContext>().map(|c| c.state)
}

/// Root provider coordinating selected value, live query, keyboard navigation, and popup open
/// state for a Combobox.
#[cfg(all(feature = "button", feature = "text-input"))]
#[component]
pub fn Root(
    #[prop(default)] value: OptProp<Option<String>>,
    #[prop(default)] default_value: Option<String>,
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<Option<String>>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    children: AnyView,
) -> impl View {
    let val_sig = use_controlled_signal(value, default_value, on_value_change);
    let open_sig = use_controlled_signal(open, default_open, on_open_change);
    let open_copy = CopyProp::from_derived({
        let s = open_sig;
        move || s.get()
    });
    let latch = use_close_latch(open_copy);
    let explicit = untrack(|| id.get()).map(Cow::into_owned);
    let base = use_instance_id("nv-combobox", explicit.as_deref());

    let initial_val = untrack(|| val_sig.get());
    let initial_open = untrack(|| open_sig.get());
    let mut initial_state = ComboboxState::new(Vec::new(), false);
    if let Some(ref v) = initial_val {
        initial_state = initial_state
            .with_selected(vec![v.clone()])
            .with_initial_query(v.clone());
        initial_state.set_filtering_active(false);
    }
    if initial_open {
        initial_state.open();
    }

    let state = LocalSignal::new(initial_state);
    let value_gen = LocalSignal::new(0u32);
    let label_cache: Rc<RefCell<BTreeMap<String, String>>> = Rc::new(RefCell::new(BTreeMap::new()));
    let last_val = StoredValue::new(initial_val);
    let last_open = StoredValue::new(initial_open);

    let cache_eff = Rc::clone(&label_cache);
    create_effect(move || {
        let next_val = val_sig.get();
        if last_val.with(|prev| *prev != next_val) {
            last_val.set(next_val.clone());
            state.with_mut(|s| {
                if let Some(ref v) = next_val {
                    let display = s
                        .options()
                        .iter()
                        .find(|o| o.value == *v)
                        .map(|o| o.label.clone())
                        .or_else(|| cache_eff.borrow().get(v).cloned())
                        .unwrap_or_else(|| v.clone());
                    s.set_selected(vec![v.clone()]);
                    s.set_filtering_active(false);
                    s.set_query_only(display);
                } else {
                    s.set_selected(Vec::new());
                    s.set_filtering_active(true);
                    s.set_query_only(String::new());
                }
            });
            let next_gen = untrack(|| value_gen.get()).wrapping_add(1);
            value_gen.set(next_gen);
        }
    });

    create_effect(move || {
        let next_open = open_sig.get();
        if last_open.get() != next_open {
            last_open.set(next_open);
            state.with_mut(|s| {
                if next_open {
                    s.open();
                } else {
                    s.close();
                }
            });
        }
    });

    provide_context(ComboboxContext {
        state,
        value_gen,
        label_cache,
        value: val_sig,
        open: open_sig,
        latch,
        disabled: disabled.into_copy(),
        base_id: base.clone(),
        content_id: format!("{base}-listbox"),
        highlight_last_on_open: StoredValue::new(false),
    });
    children
}

/// Native text input (`nv.text_input`) driving the enclosing [`Root`] combobox filter query,
/// keyboard navigation (`ArrowDown`/`ArrowUp`/`Home`/`End`/`Enter`/`Escape`), and
/// `aria-activedescendant`.
#[cfg(all(feature = "button", feature = "text-input"))]
#[component]
pub fn Input(
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let ctx = try_use_context::<ComboboxContext>();
    let placeholder_copy = placeholder.into_copy();
    let nv_copy = nv_style.into_copy();
    let row_prop = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            let mut row = TextInputValue::default();
            if let Some(c) = ctx.as_ref() {
                row.value = c.state.with(|s| s.query().to_owned());
                row.value_gen = c.value_gen.get();
                row.read_only = c.disabled.get();
            }
            if let Some(ph) = placeholder_copy.get() {
                row.placeholder = ph.into_owned();
            }
            row
        }
    }));

    let mut aria = AriaProps::new()
        .role(AriaRole::ComboBox)
        .has_popup(AriaHasPopup::Listbox)
        .autocomplete(AriaAutoComplete::List)
        .label(accessibility_label);
    if let Some(c) = ctx.as_ref() {
        let s_open = c.open;
        let state_sig = c.state;
        let base_id = c.base_id.clone();
        aria = aria
            .controls(c.content_id.clone())
            .expanded(move || {
                Some(if s_open.get() {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            })
            .active_descendant(OptTextProp::Derived(Box::new(move || {
                if !s_open.get() {
                    return None;
                }
                state_sig.with(|s| s.active_option_id(&base_id).map(Cow::Owned))
            })));
    }

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.disabled.get())
    }));
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node)
                .focusable(!*d)
                .disabled(*d)
                .captures_text_keys(true);
        },
    )));
    mods.push(table_value::<TextInputValue, _>(row_prop));

    let mut leaf = LeafNode::new()
        .test_id(test_id)
        .data_slot("combobox-input")
        .aria(aria)
        .class(class)
        .with(mods);

    if let Some(c) = ctx {
        let c_change = c.clone();
        let c_comp_start = c.clone();
        let c_comp_end = c.clone();
        let c_key = c;

        leaf = leaf
            .on_event::<TextInputTable>(TextInputEvent::Change, move |cx| {
                if untrack(|| c_change.disabled.get()) {
                    return;
                }
                let text = cx.event().text().to_owned();
                c_change.state.with_mut(|s| s.set_query(text));
                c_change.set_open(true);
            })
            .on_event::<TextInputTable>(TextInputEvent::CompositionStart, move |_| {
                c_comp_start.state.with_mut(|s| s.set_composing(true));
            })
            .on_event::<TextInputTable>(TextInputEvent::CompositionEnd, move |_| {
                c_comp_end.state.with_mut(|s| s.set_composing(false));
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if untrack(|| c_key.disabled.get()) {
                    return;
                }
                let key = cx.event().key().to_owned();
                let was_open = untrack(|| c_key.open.get());
                let act = c_key.state.with_mut(|s| {
                    if was_open && !s.is_open() {
                        s.open();
                    } else if !was_open && s.is_open() {
                        s.close();
                    }
                    s.handle_key(&key)
                });
                if act != ComboboxAction::None {
                    cx.stop_propagation();
                }
                match act {
                    ComboboxAction::Opened => {
                        c_key.highlight_last_on_open.set(key == "ArrowUp");
                        c_key.set_open(true);
                    }
                    ComboboxAction::Closed => {
                        c_key.set_open(false);
                    }
                    ComboboxAction::Selected(val) => {
                        c_key.bump_value_gen();
                        c_key.value.set(Some(val));
                        c_key.set_open(false);
                    }
                    ComboboxAction::Highlighted(_)
                    | ComboboxAction::Deselected(_)
                    | ComboboxAction::RemovedLastTag(_)
                    | ComboboxAction::None => {}
                }
            });
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        leaf = leaf.style(move || nv_copy.get().unwrap_or_default());
    }
    leaf
}

/// Toggle button opening or closing the enclosing [`Root`] combobox popup.
#[cfg(all(feature = "button", feature = "text-input"))]
#[component]
pub fn Trigger(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<ComboboxContext>();
    let disabled = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.disabled.get())
    }));
    let aria_expanded = ctx.as_ref().map(|c| {
        let s_open = c.open;
        OptProp::Derived(Box::new(move || {
            Some(if s_open.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });
    let aria_controls = ctx
        .as_ref()
        .map(|c| OptTextProp::Static(Some(Cow::Owned(c.content_id.clone()))))
        .unwrap_or_default();
    let on_press = ctx.map(|c| {
        Callback::new(move |()| {
            let cur = untrack(|| c.open.get());
            c.set_open(!cur);
        })
    });
    let mut mods = ModifierList::new();
    mods.push(AnyModifier::new(table_fn(|tx, node| {
        tx.edit::<Interaction>(node).keep_focus_on_press(true);
    })));
    mods.extend_list(with);

    let mut b = Pressable::builder()
        .disabled(disabled)
        .test_id(test_id)
        .data_slot("combobox-trigger")
        .accessibility_label(accessibility_label)
        .aria_controls(aria_controls)
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children);
    if let Some(exp) = aria_expanded {
        b = b.aria_expanded(exp);
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Listbox popup content mounted while [`Root`] is open.
#[cfg(all(feature = "button", feature = "text-input"))]
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ComboboxContext>();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let mut mods = ModifierList::new();
        let mut cid = None;
        let mut close_hook = None;
        if let Some(c) = ctx.as_ref() {
            let open_copy = CopyProp::from_derived({
                let s = c.open;
                move || s.get()
            });
            let c_close = c.clone();
            let on_close = Callback::new(move |()| c_close.set_open(false));
            mods.extend_list(overlay_modifiers(
                OverlayLayer::Popover,
                open_copy,
                CopyProp::from_static(true),
                CopyProp::from_static(true),
            ));
            mods.push(AnyModifier::new(table_fn(|tx, node| {
                tx.edit::<Interaction>(node).keep_focus_on_press(true);
            })));
            cid = Some(c.content_id.clone());
            close_hook = Some((open_copy, on_close));
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("combobox-content")
            .aria(AriaProps::new().role(AriaRole::ListBox))
            .class(move || class_copy.get())
            .with(mods);
        if let Some(id) = cid {
            node = node.debug_id(id);
        }
        if let Some((open_copy, on_close)) = close_hook {
            node = with_overlay_close(node, open_copy, on_close);
        }
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        let rendered_children = children.call();
        if let Some(c) = ctx.as_ref() {
            let c_hl = c.clone();
            create_effect(move || {
                if c_hl.highlight_last_on_open.get() {
                    let has_opts = c_hl.state.with(|s| !s.options().is_empty());
                    if has_opts {
                        c_hl.highlight_last_on_open.set(false);
                        c_hl.state.with_mut(ComboboxState::highlight_last);
                    }
                }
            });
        }
        node.child(rendered_children)
    })
}

#[cfg(all(test, feature = "button", feature = "text-input"))]
mod tests;
