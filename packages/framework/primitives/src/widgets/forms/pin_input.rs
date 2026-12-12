//! Unstyled compound PinInput / OTP primitive (`pin_input::{Root, Slot, PinInputState}`).
//!
//! Supports fixed-length OTP / verification codes with auto-advance, paste splitting, backspace
//! stepping, optional character masking, numeric-only filtering, and `on_complete`.

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Interaction};
use nativeview_view::{
    component, table_effect, AnyModifier, AnyView, AriaProps, ModifierList, Node, OptProp,
    OptTextProp, Prop, Text, View,
};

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
    mask: bool,
    disabled: CopyProp<bool>,
    on_change: Option<Callback<String>>,
    on_complete: Option<Callback<String>>,
}

impl PinInputContext {
    fn notify(&self) {
        let (val, complete) = untrack(|| self.state.with(|s| (s.value(), s.is_complete())));
        if let Some(cb) = self.on_change {
            let _ = cb.try_call(val.clone());
        }
        if complete && let Some(cb) = self.on_complete {
            let _ = cb.try_call(val);
        }
    }
}

/// Root provider managing OTP / PIN slots and keyboard input.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default = 6)] length: usize,
    #[prop(default = true)] numeric_only: bool,
    #[prop(default = false)] mask: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_complete: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let state = LocalSignal::new(PinInputState::new(length, numeric_only));
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();
    let ctx = PinInputContext {
        state,
        mask,
        disabled: dis_copy,
        on_change: on_value_change,
        on_complete,
    };
    provide_context(ctx.clone());

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || dis_copy.get()));
    mods.push(AnyModifier::new(table_effect(dis_prop, move |tx, node, d: &bool| {
        tx.edit::<Interaction>(node).focusable(!*d).disabled(*d);
    })));
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("pin-input-root")
        .aria(AriaProps::new().role(AriaRole::Group).label(accessibility_label))
        .class(class)
        .with(mods)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if untrack(|| ctx.disabled.get()) {
                return;
            }
            let key = cx.event().key();
            let changed = match key {
                "Backspace" => {
                    cx.stop_propagation();
                    ctx.state.with_mut(PinInputState::backspace)
                }
                "ArrowLeft" => {
                    cx.stop_propagation();
                    ctx.state.with_mut(|s| s.move_by(-1));
                    false
                }
                "ArrowRight" => {
                    cx.stop_propagation();
                    ctx.state.with_mut(|s| s.move_by(1));
                    false
                }
                k if k.chars().count() == 1 => {
                    cx.stop_propagation();
                    ctx.state.with_mut(|s| s.insert_text(k))
                }
                _ => false,
            };
            if changed {
                ctx.notify();
            }
        });
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Individual character slot at `index` inside a [`Root`] PinInput.
#[component]
pub fn Slot(
    index: usize,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let ctx = try_use_context::<PinInputContext>();
    let nv_copy = nv_style.into_copy();
    let ctx_click = ctx.clone();
    let mut node = Node::new()
        .data_slot("pin-input-slot")
        .class(class)
        .with(with)
        .on_press(move |_| {
            if let Some(c) = ctx_click.as_ref() {
                c.state.with_mut(|s| s.focus(index));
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
}
