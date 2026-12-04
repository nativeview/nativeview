//! Standalone `nve.text_input` capability module: [`TextInput`], [`TextInputEvent`],
//! [`InputKind`], [`InputMode`], and [`AutofillHint`].

pub mod input_hints;

use nve_abi::{EventEnum, Key64, NveAbi};
use nve_store::{NveTable, Str};

pub use input_hints::{AutofillHint, InputKind, InputMode};

/// Events emitted by the [`TextInput`] table (`nve.text_input`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NveAbi)]
#[nve_abi(name = "NveTextInputEvent", c_prefix = "NVE_TEXT_INPUT_EVENT_")]
pub enum TextInputEvent {
    Change = 0,
    Submit = 1,
    CompositionStart = 2,
    CompositionUpdate = 3,
    CompositionEnd = 4,
}

/// Text input field (`nve.text_input`).
///
/// The first 12 fields keep the exact wire layout of the transitional `nve_tables::tables::TextInput`
/// row; the trailing `value_gen` word replaces `SceneFact::ValueGeneration` cleanly for controlled
/// value resets without perturbing prefix word offsets.
#[derive(NveTable)]
#[nve_table(
    name = "nve.text_input",
    storage = "sparse",
    flags = "publish | no_inline_context",
    priority = 40,
    events = TextInputEvent
)]
pub struct TextInput {
    #[effect(paint, semantics)]
    pub value: Str,
    #[effect(paint, semantics)]
    pub placeholder: Str,
    #[effect(semantics)]
    pub pattern: Str,
    #[effect(realize, measure, semantics)]
    pub multiline: bool,
    #[effect(realize, paint, semantics)]
    pub secure: bool,
    #[effect(semantics)]
    pub read_only: bool,
    #[effect(semantics)]
    pub required: bool,
    #[effect(layout, paint, semantics)]
    pub input_kind: InputKind,
    #[effect(semantics)]
    pub input_mode: InputMode,
    #[effect(semantics)]
    pub autofill: Option<AutofillHint>,
    /// Optional minimum character length (`None` = unconstrained).
    #[effect(semantics)]
    pub min_length: Option<u16>,
    /// Optional maximum character length (`None` = unconstrained).
    #[effect(semantics)]
    pub max_length: Option<u16>,
    /// Monotonic controlled-value generation counter (`0` = default). Incrementing notifies native
    /// hosts to re-apply `value` even when the string text is unchanged.
    #[effect(paint)]
    pub value_gen: u32,
}

const _: () = assert!(TextInput::DESC.key.0 == Key64::of("nve.text_input").0);
const _: () = assert!(TextInput::DESC.words() == 13);
const _: () = assert!(TextInput::DESC.events_word == 0);
const _: () = assert!(TextInput::DESC.fields.len() == 13);
const _: () = assert!(TextInput::DESC.fields[12].word == 12);
const _: () = assert!(core::mem::size_of::<TextInputEvent>() == 1);
const _: () = assert!(TextInputEvent::COUNT == 5);
const _: () = assert!(TextInputEvent::EVENT_SET.flags);

#[cfg(test)]
mod tests {
    use super::*;
    use nve_abi::schema::NveEnumSchema;
    use nve_abi::{EventId, EventSet};
    use nve_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn text_input_table_key_words_defaults_and_roundtrip() {
        assert_eq!(TextInput::DESC.name, "nve.text_input");
        assert_eq!(TextInput::DESC.key, Key64::of("nve.text_input"));
        assert_eq!(TextInput::DESC.words(), 13);
        assert_eq!(TextInput::DESC.events_word, 0);
        assert_eq!(TextInput::DESC.realization_priority, 40);
        assert_eq!(TextInput::DESC.fields[12].name, "value_gen");
        assert_eq!(TextInput::DESC.fields[12].word, 12);

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();

        // Default row values.
        let n_def = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<TextInput>(n);
            tx.commit_into(&mut changes);
            n
        };
        let def = store.try_row::<TextInput>(n_def).expect("default row");
        assert_eq!(def.value(), "");
        assert_eq!(def.placeholder(), "");
        assert_eq!(def.pattern(), "");
        assert!(!def.multiline());
        assert!(!def.secure());
        assert!(!def.read_only());
        assert!(!def.required());
        assert_eq!(def.input_kind(), InputKind::Text);
        assert_eq!(def.input_mode(), InputMode::Text);
        assert_eq!(def.autofill(), None);
        assert_eq!(def.min_length(), None);
        assert_eq!(def.max_length(), None);
        assert_eq!(def.value_gen(), 0);
        assert_eq!(def.listeners(), EventSet::EMPTY);

        // Full field + event set round-trip.
        let n_full = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n_def, n]);
            tx.edit::<TextInput>(n)
                .value("hunter2")
                .placeholder("Password")
                .pattern("[A-Za-z0-9]{8,}")
                .multiline(false)
                .secure(true)
                .read_only(true)
                .required(true)
                .input_kind(InputKind::Password)
                .input_mode(InputMode::Numeric)
                .autofill(Some(AutofillHint::CurrentPassword))
                .min_length(Some(8))
                .max_length(Some(64))
                .value_gen(42)
                .listen(TextInputEvent::Change)
                .listen(TextInputEvent::Submit)
                .listen(TextInputEvent::CompositionEnd);
            tx.commit_into(&mut changes);
            n
        };
        let row = store.try_row::<TextInput>(n_full).expect("populated row");
        assert_eq!(row.value(), "hunter2");
        assert_eq!(row.placeholder(), "Password");
        assert_eq!(row.pattern(), "[A-Za-z0-9]{8,}");
        assert!(!row.multiline());
        assert!(row.secure());
        assert!(row.read_only());
        assert!(row.required());
        assert_eq!(row.input_kind(), InputKind::Password);
        assert_eq!(row.input_mode(), InputMode::Numeric);
        assert_eq!(row.autofill(), Some(AutofillHint::CurrentPassword));
        assert_eq!(row.min_length(), Some(8));
        assert_eq!(row.max_length(), Some(64));
        assert_eq!(row.value_gen(), 42);
        assert!(row.listeners().contains(TextInputEvent::Change));
        assert!(row.listeners().contains(TextInputEvent::Submit));
        assert!(!row.listeners().contains(TextInputEvent::CompositionStart));
        assert!(row.listeners().contains(TextInputEvent::CompositionEnd));

        // Incrementing value_gen preserves all other fields.
        {
            let mut tx = store.tx();
            tx.edit::<TextInput>(n_full)
                .value_gen(43)
                .unlisten(TextInputEvent::Submit);
            tx.commit_into(&mut changes);
        }
        let updated = store.try_row::<TextInput>(n_full).expect("updated row");
        assert_eq!(updated.value_gen(), 43);
        assert_eq!(updated.value(), "hunter2");
        assert!(!updated.listeners().contains(TextInputEvent::Submit));
        assert!(updated.listeners().contains(TextInputEvent::Change));
    }

    #[test]
    fn text_input_event_abi_and_event_set() {
        assert_eq!(TextInputEvent::COUNT, 5);
        assert_eq!(TextInputEvent::SCHEMA.name, "NveTextInputEvent");
        assert_eq!(TextInputEvent::SCHEMA.c_prefix, Some("NVE_TEXT_INPUT_EVENT_"));
        assert_eq!(TextInputEvent::EVENT_SET.name, "TextInputEventSet");

        let expected = [
            (TextInputEvent::Change, 0u32),
            (TextInputEvent::Submit, 1u32),
            (TextInputEvent::CompositionStart, 2u32),
            (TextInputEvent::CompositionUpdate, 3u32),
            (TextInputEvent::CompositionEnd, 4u32),
        ];
        for (ev, id) in expected {
            assert_eq!(ev.event_id(), EventId(id));
            assert_eq!(ev.bit(), 1u32 << id);
            assert_eq!(TextInputEvent::from_event_id(EventId(id)), Some(ev));
        }
        assert_eq!(TextInputEvent::from_event_id(EventId(5)), None);

        let set: EventSet<TextInputEvent> = TextInputEvent::Change
            | TextInputEvent::CompositionStart
            | TextInputEvent::CompositionEnd;
        assert_eq!(set.raw(), (1 << 0) | (1 << 2) | (1 << 4));
        assert_eq!(set.len(), 3);
        assert!(set.contains(TextInputEvent::Change));
        assert!(!set.contains(TextInputEvent::Submit));
        assert!(set.contains(TextInputEvent::CompositionStart));
        assert!(set.contains(TextInputEvent::CompositionEnd));
    }

    #[test]
    fn input_kind_mode_and_autofill_roundtrips() {
        let kinds = [
            ("text", InputKind::Text),
            ("EMAIL", InputKind::Email),
            ("password", InputKind::Password),
            ("tel", InputKind::Tel),
            ("url", InputKind::Url),
            ("number", InputKind::Number),
            ("search", InputKind::Search),
            ("date", InputKind::Date),
            ("time", InputKind::Time),
            ("hidden", InputKind::Hidden),
        ];
        for (tok, expected) in kinds {
            assert_eq!(InputKind::parse(tok), Some(expected));
        }
        assert_eq!(InputKind::parse("bogus"), None);

        for &mode in InputMode::ALL {
            let tok = mode.whatwg_token();
            assert_eq!(InputMode::from_whatwg_token(tok), Some(mode));
            assert_eq!(
                InputMode::from_whatwg_token(&format!(" {} ", tok.to_ascii_uppercase())),
                Some(mode)
            );
            assert_eq!(mode.to_string(), tok);
            assert!(!mode.as_apple_keyboard_type().is_empty());
            assert!(!mode.as_android_input_type().is_empty());
        }
        assert_eq!(InputMode::from_whatwg_token("invalid"), None);

        for &hint in AutofillHint::ALL {
            let tok = hint.whatwg_token();
            assert_eq!(AutofillHint::from_whatwg_token(tok), Some(hint));
            assert_eq!(
                AutofillHint::from_whatwg_token(&format!("  {}  ", tok.to_ascii_uppercase())),
                Some(hint)
            );
            assert_eq!(hint.to_string(), tok);
            if hint == AutofillHint::Off {
                assert_eq!(hint.as_apple_content_type(), None);
                assert_eq!(hint.as_android_autofill_hint(), None);
            } else {
                assert!(hint.as_apple_content_type().is_some());
                assert!(hint.as_android_autofill_hint().is_some());
            }
        }
        assert_eq!(AutofillHint::from_whatwg_token("unknown"), None);
    }
}
