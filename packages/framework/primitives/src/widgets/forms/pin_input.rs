//! Unstyled compound PinInput / OTP primitive (`pin_input::{Root, Slot, PinInputState}`).
//!
//! Backed by a focusable sr-only native `nv.text_input` so mobile soft keyboards, SMS OTP
//! autofill (`AutofillHint::OneTimeCode`), and multi-character clipboard paste splitting reach
//! [`PinInputState::insert_text`]. Clicking any [`Slot`] updates `data-active` and routes focus
//! to the backing input.

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Interaction, Overflow};
use nativeview_text_input::{
    AutofillHint, InputMode, TextInput as TextInputTable, TextInputEvent, TextInputValue,
};
use nativeview_view::{
    component, table_effect, table_fn, table_value, use_node_ref, AnyModifier, AnyView, AriaProps,
    LeafNode, ModifierList, Node, NodeRef, OptProp, OptTextProp, Prop, Text, View,
};

use crate::focus::notify_focus_scope;
use crate::id::use_instance_id;

/// Pure state machine for a fixed-length OTP / PIN input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinInputState {
    slots: Vec<Option<char>>,
    active_index: usize,
    numeric_only: bool,
}

impl PinInputState {
    /// Creates a new empty [`PinInputState`] with `length` slots (clamped to `>= 1`).
    #[must_use]
    pub fn new(length: usize, numeric_only: bool) -> Self {
        Self {
            slots: vec![None; length.max(1)],
            active_index: 0,
            numeric_only,
        }
    }

    /// Number of slots.
    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` when every slot is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Returns the currently focused slot index.
    #[inline]
    pub fn active_index(&self) -> usize {
        self.active_index
    }

    /// Moves focus to `index` (clamped).
    #[inline]
    pub fn focus(&mut self, index: usize) {
        self.active_index = index.min(self.slots.len().saturating_sub(1));
    }

    /// Returns the character at `index`, if filled.
    #[inline]
    pub fn slot(&self, index: usize) -> Option<char> {
        self.slots.get(index).copied().flatten()
    }

    /// Concatenated value of all filled slots.
    #[must_use]
    pub fn value(&self) -> String {
        self.slots.iter().flatten().collect()
    }

    /// Returns `true` when every slot is filled.
    #[inline]
    pub fn is_complete(&self) -> bool {
        self.slots.iter().all(Option::is_some)
    }

    /// Inserts a single character or pasted string starting at `active_index`, advancing focus.
    /// Returns `true` if any slot changed.
    pub fn insert_text(&mut self, text: &str) -> bool {
        let mut changed = false;
        for ch in text.chars() {
            if self.numeric_only && !ch.is_ascii_digit() {
                continue;
            }
            if ch.is_control() || ch.is_whitespace() {
                continue;
            }
            if self.active_index < self.slots.len() {
                self.slots[self.active_index] = Some(ch);
                changed = true;
                if self.active_index + 1 < self.slots.len() {
                    self.active_index += 1;
                }
            }
        }
        changed
    }

    /// Reconciles a `TextInputEvent::Change` string (`next_text`) against the prior synced
    /// `prev_value`, supporting single-char entry, mobile soft-keyboard backspace, and multi-char
    /// clipboard paste / SMS OTP autofill splitting.
    pub fn apply_text_input(&mut self, prev_value: &str, next_text: &str) -> bool {
        if next_text == prev_value {
            return false;
        }
        if next_text.len() < prev_value.len() && prev_value.starts_with(next_text) {
            let removed = prev_value
                .chars()
                .count()
                .saturating_sub(next_text.chars().count());
            let mut changed = false;
            for _ in 0..removed {
                changed |= self.backspace();
            }
            return changed;
        }
        if let Some(added) = next_text.strip_prefix(prev_value) {
            return self.insert_text(added);
        }
        // Full replacement (e.g. clipboard paste or OS OTP autofill over existing digits).
        for slot in &mut self.slots {
            *slot = None;
        }
        self.active_index = 0;
        self.insert_text(next_text) || !prev_value.is_empty()
    }

    /// Handles `Backspace`: clears current slot if filled, otherwise steps back and clears.
    pub fn backspace(&mut self) -> bool {
        if let Some(slot) = self.slots.get_mut(self.active_index)
            && slot.is_some()
        {
            *slot = None;
            return true;
        }
        if self.active_index > 0 {
            self.active_index -= 1;
            self.slots[self.active_index] = None;
            return true;
        }
        false
    }

    /// Handles `ArrowLeft` / `ArrowRight` navigation.
    pub fn move_by(&mut self, delta: isize) {
        let next = (self.active_index as isize + delta)
            .clamp(0, self.slots.len().saturating_sub(1) as isize) as usize;
        self.active_index = next;
    }
}

#[derive(Clone)]
struct PinInputContext {
    state: LocalSignal<PinInputState>,
    value_gen: LocalSignal<u32>,
    focused: LocalSignal<bool>,
    input_id: String,
    input_ref: NodeRef,
    mask: bool,
    disabled: CopyProp<bool>,
    on_change: Option<Callback<String>>,
    on_complete: Option<Callback<String>>,
}

impl PinInputContext {
    fn bump_gen(&self) {
        let next = untrack(|| self.value_gen.get()).wrapping_add(1);
        self.value_gen.set(next);
    }

    fn notify(&self) {
        self.bump_gen();
        let (val, complete) = untrack(|| self.state.with(|s| (s.value(), s.is_complete())));
        if let Some(cb) = self.on_change {
            let _ = cb.try_call(val.clone());
        }
        if complete && let Some(cb) = self.on_complete {
            let _ = cb.try_call(val);
        }
    }

    fn handle_key(&self, key: &str) -> (bool, bool) {
        match key {
            "Backspace" => (true, self.state.with_mut(PinInputState::backspace)),
            "ArrowLeft" => {
                self.state.with_mut(|s| s.move_by(-1));
                (true, false)
            }
            "ArrowRight" => {
                self.state.with_mut(|s| s.move_by(1));
                (true, false)
            }
            "Home" => {
                self.state.with_mut(|s| s.focus(0));
                (true, false)
            }
            "End" => {
                self.state.with_mut(|s| {
                    let last = s.len().saturating_sub(1);
                    s.focus(last);
                });
                (true, false)
            }
            k if k.chars().count() == 1 => (true, self.state.with_mut(|s| s.insert_text(k))),
            _ => (false, false),
        }
    }
}

#[cfg(feature = "web-html")]
fn slot_data_attrs(state: LocalSignal<PinInputState>, index: usize) -> ModifierList {
    use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
    let pairs = Prop::Derived(Box::new(move || {
        state.with(|s| {
            let active = if s.active_index() == index { "true" } else { "false" };
            let filled = if s.slot(index).is_some() { "true" } else { "false" };
            vec![
                ("active".to_owned(), active.to_owned()),
                ("filled".to_owned(), filled.to_owned()),
            ]
        })
    }));
    ModifierList::new().with(table_effect(pairs, |tx, node, entries: &Vec<(String, String)>| {
        let list = DataAttrList::from_pairs(entries.clone());
        tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
    }))
}

#[cfg(not(feature = "web-html"))]
#[inline]
fn slot_data_attrs(_state: LocalSignal<PinInputState>, _index: usize) -> ModifierList {
    ModifierList::new()
}

/// Root provider managing OTP / PIN slots, a focusable sr-only `nv.text_input` for soft
/// keyboards and clipboard paste, and keyboard navigation.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default = 6)] length: usize,
    #[prop(default = true)] numeric_only: bool,
    #[prop(default = false)] mask: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_complete: Option<Callback<String>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let state = LocalSignal::new(PinInputState::new(length, numeric_only));
    let value_gen = LocalSignal::new(0u32);
    let focused = LocalSignal::new(false);
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let a11y_copy = accessibility_label.into_copy();

    let explicit = untrack(|| id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-pin-input", explicit.as_deref());
    let input_id = format!("{base_id}-input");
    let input_ref = use_node_ref();

    let ctx = PinInputContext {
        state,
        value_gen,
        focused,
        input_id: input_id.clone(),
        input_ref,
        mask,
        disabled: dis_copy,
        on_change: on_value_change,
        on_complete,
    };
    provide_context(ctx.clone());

    let input_tid = untrack(|| tid_copy.get()).map(|t| Cow::Owned(format!("{t}-input")));
    let input_row = Prop::Derived(Box::new(move || TextInputValue {
        value: state.with(PinInputState::value),
        value_gen: value_gen.get(),
        read_only: dis_copy.get(),
        secure: mask,
        input_mode: if numeric_only {
            InputMode::Numeric
        } else {
            InputMode::Text
        },
        autofill: Some(AutofillHint::OneTimeCode),
        ..TextInputValue::default()
    }));

    let mut input_mods = ModifierList::new();
    let dis_in_prop = Prop::Derived(Box::new(move || dis_copy.get()));
    input_mods.push(AnyModifier::new(table_effect(
        dis_in_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node)
                .focusable(!*d)
                .disabled(*d)
                .captures_text_keys(true);
        },
    )));
    input_mods.push(table_value::<TextInputValue, _>(input_row));

    let ctx_change = ctx.clone();
    let ctx_in_key = ctx.clone();
    let hidden_input = LeafNode::new()
        .node_ref(input_ref)
        .debug_id(input_id)
        .test_id(OptTextProp::Static(input_tid))
        .data_slot("pin-input-input")
        .aria(
            AriaProps::new()
                .role(AriaRole::TextBox)
                .label(OptTextProp::Derived(Box::new(move || a11y_copy.get()))),
        )
        .style(
            TypedStyle::new()
                .position_absolute()
                .width_px(1.0)
                .height_px(1.0)
                .opacity(0.0)
                .overflow(Overflow::Hidden),
        )
        .with(input_mods)
        .on_event::<TextInputTable>(TextInputEvent::Change, move |cx| {
            if untrack(|| ctx_change.disabled.get()) {
                return;
            }
            let prev = untrack(|| ctx_change.state.with(PinInputState::value));
            let next = cx.event().text();
            let changed = ctx_change
                .state
                .with_mut(|s| s.apply_text_input(&prev, next));
            if changed {
                ctx_change.notify();
            } else {
                ctx_change.bump_gen();
            }
        })
        .on_focus(move |_| {
            focused.set_if_changed(true);
        })
        .on_blur(move |_| {
            focused.set_if_changed(false);
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if untrack(|| ctx_in_key.disabled.get()) {
                return;
            }
            let key = cx.event().key();
            if matches!(key, "Backspace" | "ArrowLeft" | "ArrowRight" | "Home" | "End") {
                let (handled, changed) = ctx_in_key.handle_key(key);
                if handled {
                    cx.stop_propagation();
                }
                if changed {
                    ctx_in_key.notify();
                }
            }
        });

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || dis_copy.get()));
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node).focusable(!*d).disabled(*d);
        },
    )));
    mods.extend_list(with);

    let ctx_root_key = ctx;
    let mut node = Node::new()
        .test_id(move || tid_copy.get())
        .data_slot("pin-input-root")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(OptTextProp::Derived(Box::new(move || a11y_copy.get()))),
        )
        .class(class)
        .with(mods)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if untrack(|| ctx_root_key.disabled.get()) {
                return;
            }
            let (handled, changed) = ctx_root_key.handle_key(cx.event().key());
            if handled {
                cx.stop_propagation();
            }
            if changed {
                ctx_root_key.notify();
            }
        });
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(hidden_input).child(children)
}

/// Individual character slot at `index` inside a [`Root`] PinInput.
///
/// Emits `data-active="true|false"` and `data-filled="true|false"` (when `web-html` is enabled),
/// preserves input focus on press, and routes focus to the backing `nv.text_input` when clicked.
#[component]
pub fn Slot(
    index: usize,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let ctx = try_use_context::<PinInputContext>();
    let nv_copy = nv_style.into_copy();
    let ctx_click = ctx.clone();

    let mut mods = ModifierList::new();
    mods.push(AnyModifier::new(table_fn(|tx, node| {
        tx.edit::<Interaction>(node).keep_focus_on_press(true);
    })));
    if let Some(c) = ctx.as_ref() {
        mods.extend_list(slot_data_attrs(c.state, index));
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("pin-input-slot")
        .class(class)
        .with(mods)
        .on_press(move |cx| {
            if let Some(c) = ctx_click.as_ref()
                && !untrack(|| c.disabled.get())
            {
                c.state.with_mut(|s| s.focus(index));
                c.focused.set_if_changed(true);
                notify_focus_scope(&c.input_id);
                if let Some(input_node) = c.input_ref.peek() {
                    let surface = cx.event().surface();
                    let ts = cx.event().timestamp();
                    cx.reentrant_buf().push_focus(surface, input_node, ts);
                }
            }
        })
        .child(Text(move || {
            ctx.as_ref()
                .and_then(|c| {
                    c.state.with(|s| {
                        s.slot(index)
                            .map(|ch| if c.mask { "•".to_owned() } else { ch.to_string() })
                    })
                })
                .unwrap_or_default()
        }));
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_tables::TestIdExt;
    use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
    use nativeview_view::ReactiveSurface;

    use super::*;

    #[test]
    fn pin_input_paste_split_numeric_filter_and_backspace() {
        let mut s = PinInputState::new(4, true);
        assert!(s.insert_text("12-a34"));
        assert_eq!(s.value(), "1234");
        assert!(s.is_complete());
        assert!(s.backspace());
        assert_eq!(s.value(), "123");
        assert!(!s.is_complete());
    }

    #[test]
    fn pin_input_headless_backing_text_input_paste_splitting_slot_click_and_data_active() {
        let completed: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let comp_cb = Rc::clone(&completed);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let comp = Rc::clone(&comp_cb);
            Root::builder()
                .length(4)
                .numeric_only(true)
                .test_id("otp")
                .on_complete(move |code| *comp.borrow_mut() = Some(code))
                .children(AnyView::new((
                    Slot::builder().index(0).test_id("otp-0").build(),
                    Slot::builder().index(1).test_id("otp-1").build(),
                    Slot::builder().index(2).test_id("otp-2").build(),
                    Slot::builder().index(3).test_id("otp-3").build(),
                )))
                .build()
        });

        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let input_node = surface.store().get_by_test_id("otp-input").unwrap();
        let ti = surface.store().try_row::<TextInputTable>(input_node).unwrap();
        assert_eq!(ti.input_mode(), InputMode::Numeric);
        assert_eq!(ti.autofill(), Some(AutofillHint::OneTimeCode));

        // Slot 0 starts active (`data-active="true"`), slot 2 is inactive.
        #[cfg(feature = "web-html")]
        {
            use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
            let read_active = |s: &ReactiveSurface, tid: &str| -> String {
                let n = s.store().get_by_test_id(tid).unwrap();
                let res = s.store().try_row::<HtmlDataAttrs>(n).unwrap().entries();
                s.store()
                    .resource::<DataAttrList>(res)
                    .unwrap()
                    .iter()
                    .find(|(k, _)| *k == "active")
                    .map(|(_, v)| v.to_owned())
                    .unwrap_or_default()
            };
            assert_eq!(read_active(&surface, "otp-0"), "true");
            assert_eq!(read_active(&surface, "otp-2"), "false");

            // Clicking slot 2 switches `data-active` to slot 2 and routes focus to hidden input.
            let slot2 = surface.store().get_by_test_id("otp-2").unwrap();
            let mut batch = EventBatchBuf::new();
            batch.push_press(SurfaceId::ROOT, slot2, TimestampUs(1), 0.0, 0.0);
            surface.dispatch_events(batch.as_validated());
            surface.commit_to(FrameId(2), &mut headless).unwrap();
            assert_eq!(read_active(&surface, "otp-0"), "false");
            assert_eq!(read_active(&surface, "otp-2"), "true");
        }

        // Reset focus to slot 0 and paste a formatted OTP string into the backing `nv.text_input`.
        let slot0 = surface.store().get_by_test_id("otp-0").unwrap();
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, slot0, TimestampUs(2), 0.0, 0.0);
        batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(3), "48-29");
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(3), &mut headless).unwrap();

        assert_eq!(completed.borrow().as_deref(), Some("4829"));
        let slot_text = |s: &ReactiveSurface, tid: &str| -> String {
            let n = s.store().get_by_test_id(tid).unwrap();
            let child = s.store().children(n)[0];
            s.store()
                .try_row::<nativeview_tables::tables::TextContent>(child)
                .map(|t| t.text().to_owned())
                .unwrap_or_default()
        };
        assert_eq!(slot_text(&surface, "otp-0"), "4");
        assert_eq!(slot_text(&surface, "otp-1"), "8");
        assert_eq!(slot_text(&surface, "otp-2"), "2");
        assert_eq!(slot_text(&surface, "otp-3"), "9");
    }
}
