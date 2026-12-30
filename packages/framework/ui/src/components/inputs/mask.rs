//! Accessible styled [`InputMask`] composing [`crate::Input`] cleanly over
//! [`nativeview_primitives::forms::input_mask`] with exact caret/selection mapping across literal
//! delimiters, IME composition guard, single-caption helper/error feedback, label click-to-focus,
//! and automatic `InputMode::Numeric` for digit-only masks.

pub use nativeview_primitives::input_mask::{
    InputMaskHandle, InputMaskState, MaskEditResult, MaskPattern, MaskSelection, MaskSlotKind,
    MaskToken, MaskValidationState, byte_to_char, char_to_byte, use_input_mask,
};

#[cfg(feature = "text-input")]
use std::{borrow::Cow, collections::VecDeque};

#[cfg(feature = "text-input")]
use nativeview_reactive::{
    Callback, CopyProp, FieldSignal, FlatStr, LocalSignal, Memo, ReadSignal, SharedAtomHandle,
    SharedSignal, SharedSignalHandle, Signal, StoredValue, create_effect, on_post_mount, untrack,
};
#[cfg(feature = "text-input")]
use nativeview_style::{StyleSpec, TypedStyle};
#[cfg(feature = "text-input")]
use nativeview_view::{
    IntoOptTextProp, ModifierList, OptProp, OptTextProp, Prop, TextProp, View, component,
    markers::{FnOptTextMarker, FnTextMarker},
};

#[cfg(feature = "text-input")]
use crate::components::inputs::input::Input;
#[cfg(feature = "text-input")]
use crate::components::inputs::text::{AutofillHint, InputMode, TextSelection};
#[cfg(feature = "text-input")]
use crate::recipes::InputSlots;

// The standard optional-text conversion erases both shared handles and
// field projections into Derived. Preserve direct writes at the prop boundary.
#[cfg(feature = "text-input")]
#[doc(hidden)]
#[derive(Default)]
pub struct MaskBinding {
    text: OptTextProp,
    shared: bool,
}

#[cfg(feature = "text-input")]
impl MaskBinding {
    fn mount(self) -> OptTextProp {
        match self.text {
            OptTextProp::Derived(read) if !self.shared => OptTextProp::MemoOptCow(Memo::new(read)),
            other => other,
        }
    }
}

// Keep conversion, subscription and ownership in IntoOptTextProp.
#[cfg(feature = "text-input")]
macro_rules! bindings {
    ($shared:literal; $($ty:ty),+ $(,)?) => {$(
        impl From<$ty> for MaskBinding {
            fn from(input: $ty) -> Self {
                Self { text: input.into_opt_text_prop(), shared: $shared }
            }
        }
    )+};
}

#[cfg(feature = "text-input")]
type Text = Cow<'static, str>;
#[cfg(feature = "text-input")]
bindings!(false; TextProp, OptTextProp, String, Option<String>, &'static str, Text, Signal<FlatStr>);
#[cfg(feature = "text-input")]
macro_rules! handles {
    ($($handle:ident),+) => {$(
        bindings!(false; $handle<String>, $handle<Option<String>>, $handle<Text>,
            $handle<Option<Text>>, $handle<&'static str>, $handle<Option<&'static str>>);
    )+};
}
#[cfg(feature = "text-input")]
handles!(LocalSignal, ReadSignal, Memo, CopyProp);
#[cfg(feature = "text-input")]
bindings!(false; FieldSignal<String>, FieldSignal<Option<String>>, FieldSignal<Text>, FieldSignal<Option<Text>>);
#[cfg(feature = "text-input")]
bindings!(true; SharedSignal<String>, SharedSignal<Option<String>>,
    SharedSignalHandle<String>, SharedSignalHandle<Option<String>>,
    SharedAtomHandle<String>, SharedAtomHandle<Option<String>>);

#[cfg(feature = "text-input")]
trait Projection {
    type Marker;
}
#[cfg(feature = "text-input")]
impl Projection for String {
    type Marker = FnTextMarker<Self>;
}
#[cfg(feature = "text-input")]
impl Projection for &'static str {
    type Marker = FnTextMarker<Self>;
}
#[cfg(feature = "text-input")]
impl Projection for Text {
    type Marker = FnTextMarker<Self>;
}
#[cfg(feature = "text-input")]
impl<S> Projection for Option<S> {
    type Marker = FnOptTextMarker<S>;
}

#[cfg(feature = "text-input")]
impl<F, R: Projection> From<F> for MaskBinding
where
    F: Fn() -> R + IntoOptTextProp<R::Marker>,
{
    fn from(read: F) -> Self {
        read.into_opt_text_prop().into()
    }
}

#[cfg(all(feature = "text-input", feature = "origins"))]
impl nativeview_view::origins::template::LiveScalar for MaskBinding {
    fn from_live_expr(expr: &nativeview_view::__macro_support::LiveExpr) -> Result<Self, String> {
        use nativeview_view::origins::template::{LiveProp, LivePropL7TextProp};
        (&&&&&&LiveProp::<OptTextProp>::new())
            .nv_live_parse(expr)
            .map(Self::from)
    }
}

// A model notification is an answer in the edit's own flush. Later writes
// must identify an outstanding proposal by its normalized slots.
#[cfg(feature = "text-input")]
struct Validation {
    last_reported: MaskValidationState,
    pending_edits: VecDeque<String>,
    in_edit_flush: bool,
    accepted: bool,
    ready: VecDeque<(MaskValidationState, Option<String>)>,
    editor_write: bool,
}

#[cfg(feature = "text-input")]
impl Validation {
    fn propose(&mut self, raw: String) {
        const MAX_OUTSTANDING: usize = 16;
        if self.pending_edits.len() == MAX_OUTSTANDING {
            self.pending_edits.pop_front();
        }
        self.pending_edits.push_back(raw);
    }

    fn answer_matches(&mut self, raw: &str) -> bool {
        if self.pending_edits.is_empty() {
            return false;
        }
        if self.in_edit_flush {
            self.pending_edits.clear();
            return true;
        }
        // Prefer an exact later answer over a possible truncation of an
        // earlier proposal. A newer answer supersedes older proposals.
        let index = self
            .pending_edits
            .iter()
            .position(|target| target == raw)
            .or_else(|| {
                self.pending_edits
                    .iter()
                    .position(|target| target.starts_with(raw))
            });
        if let Some(index) = index {
            self.pending_edits.drain(..=index);
            true
        } else {
            self.pending_edits.clear();
            false
        }
    }

    fn capture(&mut self, state: &InputMaskState, complete: bool) {
        if !std::mem::take(&mut self.accepted) {
            return;
        }
        let current = state.validation();
        if self.last_reported != current {
            self.last_reported = current;
            let text = (complete && current.is_complete()).then(|| state.formatted().to_owned());
            self.ready.push_back((current, text));
        }
    }
}

/// Styled masked text input composing [`Input`] with declarative slot formatting, exact caret
/// mapping across literal delimiters, paste normalization, IME composition guard, and validation
/// callbacks.
#[cfg(feature = "text-input")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn InputMask(
    /// Compiled [`MaskPattern`] (e.g. `MaskPattern::us_phone()`, `MaskPattern::date_iso()`,
    /// `MaskPattern::parse("999-aaa")`, or `MaskPattern::custom(...)`).
    pattern: Prop<MaskPattern>,
    /// Controlled raw or formatted value. Leave unset for uncontrolled editing.
    /// With both change callbacks, leading literals wait for the first raw slot before reconciliation.
    #[prop(default, into)]
    value: MaskBinding,
    /// Controlled slot data. Takes priority over the formatted value.
    /// Binding a signal directly allows writing an empty string to reset a typed prefix.
    #[prop(default, into)]
    raw_value: MaskBinding,
    /// Initial raw or formatted value when uncontrolled.
    #[prop(default)]
    default_value: TextProp,
    /// Optional external [`InputMaskHandle`] for imperative inspection and mutation.
    #[prop(optional)]
    handle: Option<InputMaskHandle>,
    #[prop(default)] label: OptTextProp,
    /// Optional placeholder override (defaults to `pattern.placeholder_hint()`).
    #[prop(default)]
    placeholder: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(default)] name: OptTextProp,
    #[prop(default = false)] required: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default)] autocomplete: OptProp<AutofillHint>,
    /// Optional soft-keyboard mode (defaults to [`InputMode::Numeric`] for digit-only masks).
    #[prop(default)]
    input_mode: OptProp<InputMode>,
    #[prop(default = false)] autofocus: Prop<bool>,
    #[prop(default = 0)] focus_request_gen: Prop<u32>,
    /// Fired with the formatted display value whenever input changes.
    #[prop(optional, strip_option, into)]
    on_change: Option<Callback<String>>,
    /// Fired when the stored slot characters change. Typing only a literal leaves them unchanged.
    #[prop(optional, strip_option, into)]
    on_raw_change: Option<Callback<String>>,
    /// Fired with the accepted formatted value when an edit completes the mask.
    /// The parent can transform an edit in the same reactive flush. A later
    /// answer must match the proposed slots or a prefix before the field blurs.
    #[prop(optional, strip_option, into)]
    on_complete: Option<Callback<String>>,
    /// Fired whenever [`MaskValidationState`] changes.
    #[prop(optional, strip_option, into)]
    on_validation_change: Option<Callback<MaskValidationState>>,
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: InputSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] input_with: ModifierList,
) -> impl View {
    let pattern_copy = pattern.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let input_mode_copy = input_mode.into_copy();
    let is_controlled = !matches!(
        (&raw_value.text, &value.text),
        (OptTextProp::Static(None), OptTextProp::Static(None))
    );
    let mask_handle = handle.unwrap_or_else(|| {
        let pattern = untrack(|| pattern_copy.get());
        if is_controlled {
            InputMaskHandle::new(pattern)
        } else {
            InputMaskHandle::with_initial(pattern, &untrack(|| default_value.get()))
        }
    });

    let value_gen = LocalSignal::new(0u32);
    let selection = LocalSignal::new(Option::<TextSelection>::None);
    let selection_gen = LocalSignal::new(0u32);
    let bump = |generation: LocalSignal<u32>| {
        let _ = generation.try_write(|g| *g = g.wrapping_add(1).max(1));
    };
    let publish_selection = move |text: &str| {
        let range = mask_handle.selection();
        let byte = |pos| char_to_byte(text, pos) as u32;
        let _ = selection.try_set(Some(TextSelection::new(
            byte(range.anchor),
            byte(range.focus),
        )));
        bump(selection_gen);
    };
    let publish_external = move |edit: Option<MaskEditResult>| {
        if let Some(edit) = edit {
            bump(value_gen);
            // Preserve native selection on first focus. Once we have published
            // a selection, keep its offsets valid when a parent replaces the text.
            if selection.try_with_untracked(Option::is_some) == Ok(true) {
                publish_selection(&edit.formatted);
            }
        }
    };

    let validation = StoredValue::new(Validation {
        last_reported: mask_handle
            .with_untracked(InputMaskState::validation)
            .unwrap_or(MaskValidationState::Empty),
        pending_edits: VecDeque::new(),
        in_edit_flush: false,
        accepted: false,
        ready: VecDeque::new(),
        editor_write: false,
    });
    let pending = StoredValue::new(false);
    // Only the external handle can reset the editor independently of a
    // model notification. Native edits and pattern projection are ours.
    let mark_write = move || {
        if handle.is_some() {
            let _ = validation.try_write(|v| v.editor_write = true);
        }
    };
    if handle.is_some() {
        create_effect(move || {
            let _ = mask_handle.with(|state| {
                validation.with_mut(|v| {
                    if !std::mem::take(&mut v.editor_write) && !pending.get() {
                        v.pending_edits.clear();
                        v.last_reported = state.validation();
                    }
                });
            });
        });
    }

    // Take the final value after sibling effects settle. If several edits
    // share a host batch, preserve each prior transition before the next edit.
    let capture = move || {
        if validation.try_with(|v| v.accepted) == Ok(true) {
            let _ = mask_handle.with_untracked(|state| {
                validation.with_mut(|v| v.capture(state, on_complete.is_some()));
            });
        }
    };
    let deliver = move || {
        capture();
        while let Ok(Some((status, text))) = validation.try_write(|v| v.ready.pop_front()) {
            if let Some(cb) = on_validation_change {
                let _ = cb.try_call(status);
            }
            if let (Some(text), Some(cb)) = (text, on_complete)
                && validation.is_alive()
            {
                let _ = cb.try_call(text);
            }
        }
    };

    // Sync external pattern changes without subscribing to `mask_handle.state`.
    let sync_pattern = move || {
        let next_pat = pattern_copy.get();
        let needs_update = mask_handle
            .with_untracked(|s| *s.pattern() != next_pat)
            .unwrap_or(false);
        if needs_update {
            mark_write();
            publish_external(mask_handle.write(|s| s.set_pattern(next_pat)));
        }
    };
    create_effect(sync_pattern);

    // Keep parent writes separate from preedit. A commit can deliver CompositionEnd and
    // Change in one host batch, so replay the latest parent value after the whole batch.
    let sync_external = move |text: &str, raw: bool| {
        let Some((composing, changed)) = mask_handle.with_untracked(|s| {
            // A custom slot may reject its own transformed output. Check the
            // committed display before trying to parse a formatted parent echo.
            let changed = if s.raw() == text {
                !s.matches_raw(text)
            } else if raw {
                !s.matches_raw(&s.pattern().sanitize_raw(text))
            } else {
                s.committed_formatted() != text && !s.matches_raw(&s.pattern().extract_raw(text))
            };
            (s.is_composing(), changed)
        }) else {
            return;
        };
        pending.set(composing && changed);
        if composing && changed {
            // Subscribe only for the lifetime of a deferred write. Both native
            // and imperative finishes wake this effect after the event batch.
            let _ = mask_handle.with(InputMaskState::is_composing);
        } else if changed {
            mark_write();
            publish_external(mask_handle.write(|s| {
                if raw {
                    s.set_raw(text)
                } else {
                    s.set_value(text)
                }
            }));
        }
    };
    let reconcile = is_controlled.then(|| {
        let bindings = StoredValue::new((raw_value.mount(), value.mount()));
        let read_parent = move |literal: bool| {
            if pattern_copy.is_reactive() {
                untrack(sync_pattern);
            }
            let _ = bindings.try_with(|(raw_value, value)| {
                raw_value.with_str(|raw| match raw {
                    Some(text) if !literal => sync_external(text, true),
                    Some(_) => {}
                    None => value.with_str(|formatted| match formatted {
                        Some(text) => sync_external(text, false),
                        None => pending.set(false),
                    }),
                });
            });
        };
        // This effect subscribes to the parent, never to the fact that a key
        // was pressed. An unchanged direct signal write is still an answer.
        create_effect(move || {
            read_parent(false);
            if pending.get() {
                return;
            }
            let _ = mask_handle.with_untracked(|state| {
                validation.with_mut(|v| {
                    if v.answer_matches(state.raw()) {
                        v.accepted = true;
                        if !v.in_edit_flush {
                            on_post_mount(deliver);
                        }
                    } else if !v.in_edit_flush && !v.accepted {
                        v.last_reported = state.validation();
                    }
                });
            });
        });
        read_parent
    });

    let emit_result = move |prev_val: MaskValidationState, res: MaskEditResult, raw_input: &str| {
        if mask_handle.with_untracked(InputMaskState::is_composing) != Some(false) {
            return;
        }
        if res.formatted != raw_input {
            bump(value_gen);
        }
        publish_selection(&res.formatted);
        if !res.changed {
            return;
        }
        if let Some(cb) = on_change {
            let _ = cb.try_call(res.formatted.clone());
        }
        if res.raw_changed
            && validation.is_alive()
            && let Some(cb) = on_raw_change
        {
            let _ = cb.try_call(res.raw.clone());
        }
        if !validation.is_alive() {
            return;
        }
        if let Some(read_parent) = reconcile
            && (res.raw_changed || (on_change.is_some() && on_raw_change.is_none()))
        {
            untrack(|| read_parent(!res.raw_changed));
        }
        if !res.raw_changed {
            return;
        }
        let _ = mask_handle.with_untracked(|state| {
            validation.with_mut(|v| {
                if !v.in_edit_flush && v.pending_edits.is_empty() {
                    v.last_reported = prev_val;
                }
                if !v.in_edit_flush {
                    v.in_edit_flush = true;
                    // The owner can unmount in response to on_change. Run
                    // after all sibling effects and before Submit or Blur.
                    on_post_mount(move || {
                        if validation.try_write(|v| v.in_edit_flush = false).is_ok() {
                            deliver();
                        }
                    });
                }
                if is_controlled && state.raw() != res.raw && state.validation() == prev_val {
                    v.propose(res.raw);
                } else {
                    v.pending_edits.clear();
                    v.accepted = true;
                }
            });
        });
    };

    let finish = move || {
        if mask_handle.with_untracked(InputMaskState::is_composing) != Some(true) {
            return;
        }
        let Some((prev, before)) =
            mask_handle.with_untracked(|s| (s.validation(), s.formatted().to_owned()))
        else {
            return;
        };
        mark_write();
        let Some(result) = mask_handle.finish_composition() else {
            return;
        };
        if !pending.get() && (result.changed || before != result.formatted) {
            emit_result(prev, result, &before);
        }
    };

    let resolved_placeholder = OptTextProp::Derived(Box::new(move || {
        placeholder_copy
            .get()
            .or_else(|| Some(Cow::Owned(pattern_copy.get().placeholder_hint())))
    }));
    let resolved_input_mode = OptProp::Derived(Box::new(move || {
        input_mode_copy.get().or_else(|| {
            pattern_copy
                .get()
                .is_digits_only()
                .then_some(InputMode::Numeric)
        })
    }));

    let mut input_b = Input::builder()
        .value(TextProp::Derived(Box::new(move || {
            Cow::Owned(mask_handle.formatted())
        })))
        .value_gen(Prop::Derived(Box::new(move || {
            value_gen.try_with(|v| *v).unwrap_or(0)
        })))
        .selection(OptProp::Derived(Box::new(move || {
            selection.try_with(|v| *v).ok().flatten()
        })))
        .selection_gen(Prop::Derived(Box::new(move || {
            selection_gen.try_with(|v| *v).unwrap_or(0)
        })))
        .label(label)
        .placeholder(resolved_placeholder)
        .helper_text(helper_text)
        .error(error)
        .name(name)
        .required(required)
        .disabled(disabled)
        .read_only(read_only)
        .autocomplete(autocomplete)
        .input_mode(resolved_input_mode)
        .autofocus(autofocus)
        .focus_request_gen(focus_request_gen)
        .id(id)
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .class(class)
        .slots(slots)
        .nv_style(nv_style)
        .with(with)
        .input_with(input_with)
        .on_selection_change(move |sel: TextSelection| {
            // Tracked non-reactively in `InputMaskHandle` so cursor moves never re-trigger renders.
            mask_handle.set_selection_bytes(sel.anchor as usize, sel.focus as usize);
        })
        .on_composition_start(move |_: String| {
            capture();
            mark_write();
            let _ = mask_handle.write(InputMaskState::begin_composition);
        })
        .on_composition_end(move |_: String| finish())
        .on_change_with_selection(move |(next, post): (String, Option<TextSelection>)| {
            if !pending.is_alive()
                || pending.get()
                    && mask_handle.with_untracked(InputMaskState::is_composing) == Some(false)
            {
                return;
            }
            capture();
            mark_write();
            let caret = post.map(|s| s.focus as usize);
            if let Some((prev, result)) =
                mask_handle.write(|state| (state.validation(), state.apply_change_at(&next, caret)))
            {
                emit_result(prev, result, &next);
            }
        })
        .on_blur(move |()| {
            finish();
            let blur = move || {
                if validation.try_write(|v| v.pending_edits.clear()).is_ok()
                    && let Some(cb) = on_blur
                {
                    let _ = cb.try_call(());
                }
            };
            if pending.try_with(|p| *p) == Ok(true) {
                // A reply held during preedit will reconcile in the upcoming wave.
                on_post_mount(move || {
                    deliver();
                    blur();
                });
            } else if validation.try_with(|v| v.in_edit_flush) == Ok(true) {
                on_post_mount(blur);
            } else {
                blur();
            }
        });

    if let Some(cb) = on_submit {
        input_b = input_b.on_submit(move |text: String| {
            let submit = move || {
                let _ = cb.try_call(text);
            };
            if validation.try_with(|v| v.in_edit_flush) == Ok(true) {
                on_post_mount(submit);
            } else {
                submit();
            }
        });
    }

    input_b.build()
}
