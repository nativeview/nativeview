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
/// Keeps exact 12-word layout and `schema_hash` parity with the transitional
/// `nve_tables::tables::TextInput` row so both can co-exist in the same process-global `NodeStore`
/// registry until M6-2b-6 deletes `nve_tables::tables::TextInput` and `SceneFact::ValueGeneration`
/// atomically.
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
}

/// The single password rule: a [`TextInput`] is a password field when it is `secure` **or** has
/// [`InputKind::Password`] (`secure` can be cleared while `type="password"` stays).
#[inline]
pub fn is_password_input(ti: TextInputRef<'_>) -> bool {
    ti.secure() || ti.input_kind() == InputKind::Password
}

/// The single multiline rule: a [`TextInput`] is effectively multiline only when `multiline` is
/// set **and** it is not a password input (so `secure && multiline` or `Password && multiline`
/// never degrades to plaintext `<textarea>` or accepts pasted `\n`/`\t`).
#[inline]
pub fn effective_multiline(ti: TextInputRef<'_>) -> bool {
    ti.multiline() && !is_password_input(ti)
}

const _: () = assert!(TextInput::DESC.key.0 == Key64::of("nve.text_input").0);
const _: () = assert!(TextInput::DESC.words() == 12);
const _: () = assert!(TextInput::DESC.events_word == 0);
const _: () = assert!(TextInput::DESC.fields.len() == 12);
const _: () = assert!(core::mem::size_of::<TextInputEvent>() == 1);
const _: () = assert!(TextInputEvent::COUNT == 5);
const _: () = assert!(TextInputEvent::EVENT_SET.flags);

#[cfg(test)]
mod tests {
    use super::*;
    use nve_abi::schema::NveEnumSchema;
    use nve_abi::{EventId, EventSet};
    use nve_store::{ChangeSet, NodeId, NodeStore};
    use nve_test_support::count_allocs;

    nve_test_support::install_counting_allocator!();

    #[test]
    fn text_input_table_key_words_defaults_and_roundtrip() {
        assert_eq!(TextInput::DESC.name, "nve.text_input");
        assert_eq!(TextInput::DESC.key, Key64::of("nve.text_input"));
        assert_eq!(TextInput::DESC.words(), 12);
        assert_eq!(TextInput::DESC.events_word, 0);
        assert_eq!(TextInput::DESC.realization_priority, 40);

        let layout: Vec<(&str, u8, u8, u8)> = TextInput::DESC
            .fields
            .iter()
            .map(|f| (f.name, f.word, f.shift, f.bits))
            .collect();
        assert_eq!(
            layout,
            vec![
                ("value", 1, 0, 64),
                ("placeholder", 3, 0, 64),
                ("pattern", 5, 0, 64),
                ("multiline", 7, 0, 1),
                ("secure", 8, 0, 1),
                ("read_only", 9, 0, 1),
                ("required", 9, 1, 1),
                ("input_kind", 10, 0, 4),
                ("input_mode", 9, 2, 3),
                ("autofill", 9, 5, 5),
                ("min_length", 9, 10, 17),
                ("max_length", 11, 0, 17),
            ]
        );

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
        assert!(row.listeners().contains(TextInputEvent::Change));
        assert!(row.listeners().contains(TextInputEvent::Submit));
        assert!(!row.listeners().contains(TextInputEvent::CompositionStart));
        assert!(row.listeners().contains(TextInputEvent::CompositionEnd));

        // Mutating listeners and flags preserves all other fields.
        {
            let mut tx = store.tx();
            tx.edit::<TextInput>(n_full)
                .read_only(false)
                .unlisten(TextInputEvent::Submit);
            tx.commit_into(&mut changes);
        }
        let updated = store.try_row::<TextInput>(n_full).expect("updated row");
        assert!(!updated.read_only());
        assert_eq!(updated.value(), "hunter2");
        assert!(!updated.listeners().contains(TextInputEvent::Submit));
        assert!(updated.listeners().contains(TextInputEvent::Change));
    }

    #[test]
    fn exact_schema_parity_and_coexistence_with_core_table() {
        let mod_desc = TextInput::DESC;
        let core_desc = nve_tables::tables::TextInput::DESC;

        assert_eq!(mod_desc.key, core_desc.key);
        assert_eq!(mod_desc.name, core_desc.name);
        assert_eq!(mod_desc.words(), 12);
        assert_eq!(mod_desc.words(), core_desc.words());
        assert_eq!(mod_desc.schema_hash, core_desc.schema_hash);
        assert_eq!(mod_desc.storage, core_desc.storage);
        assert_eq!(mod_desc.flags, core_desc.flags);
        assert_eq!(mod_desc.realization_priority, core_desc.realization_priority);
        assert_eq!(mod_desc.str_words, core_desc.str_words);
        assert_eq!(mod_desc.resource_words, core_desc.resource_words);
        assert_eq!(mod_desc.events_word, core_desc.events_word);
        assert_eq!(mod_desc.inherited, core_desc.inherited);
        assert_eq!(mod_desc.defaults, core_desc.defaults);
        assert_eq!(mod_desc.word_effects, core_desc.word_effects);
        assert_eq!(mod_desc.events, core_desc.events);
        assert_eq!(mod_desc.fields.len(), core_desc.fields.len());

        for (mf, cf) in mod_desc.fields.iter().zip(core_desc.fields.iter()) {
            assert_eq!(mf.name, cf.name);
            assert_eq!(mf.kind, cf.kind);
            assert_eq!(mf.opt_encoding, cf.opt_encoding);
            assert_eq!(mf.word, cf.word, "field {} word", mf.name);
            assert_eq!(mf.shift, cf.shift, "field {} shift", mf.name);
            assert_eq!(mf.bits, cf.bits, "field {} bits", mf.name);
            assert_eq!(mf.effects, cf.effects, "field {} effects", mf.name);
            assert_eq!(mf.val_word, cf.val_word, "field {} val_word", mf.name);
            assert_eq!(mf.no_inherit, cf.no_inherit, "field {} no_inherit", mf.name);
        }

        // Register BOTH core and module `TextInput` tables in the same process-global `NodeStore`
        // registry: zero `SchemaMismatch` panic, and rows written through one read back cleanly
        // through the other.
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<nve_tables::tables::TextInput>(n)
                .value("coexist")
                .placeholder("Hint")
                .secure(true)
                .min_length(Some(2))
                .max_length(Some(32))
                .listen(nve_abi::TextInputEvent::Change);
            tx.commit_into(&mut changes);
            n
        };
        let as_mod = store.try_row::<TextInput>(node).expect("module view of core row");
        assert_eq!(as_mod.value(), "coexist");
        assert_eq!(as_mod.placeholder(), "Hint");
        assert!(as_mod.secure());
        assert_eq!(as_mod.min_length(), Some(2));
        assert_eq!(as_mod.max_length(), Some(32));
        assert!(as_mod.listeners().contains(TextInputEvent::Change));

        {
            let mut tx = store.tx();
            tx.edit::<TextInput>(node)
                .value("updated-by-module")
                .listen(TextInputEvent::Submit);
            tx.commit_into(&mut changes);
        }
        let as_core = store
            .try_row::<nve_tables::tables::TextInput>(node)
            .expect("core view of module row");
        assert_eq!(as_core.value(), "updated-by-module");
        assert!(as_core.listeners().contains(nve_abi::TextInputEvent::Submit));
    }

    #[test]
    fn steady_state_row_reads_and_writes_allocate_zero_times() {
        let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
        assert!(probe >= 1, "CountingAlloc must observe allocations");

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<TextInput>(n)
                .value("hello")
                .placeholder("Type here")
                .pattern(".*")
                .input_kind(InputKind::Email)
                .input_mode(InputMode::Email)
                .autofill(Some(AutofillHint::Email))
                .min_length(Some(1))
                .max_length(Some(120))
                .listen(TextInputEvent::Change);
            tx.commit_into(&mut changes);
            n
        };
        // Prime steady-state edit + ChangeSet buffers once before measuring.
        {
            let mut tx = store.tx();
            tx.edit::<TextInput>(node).read_only(true);
            tx.commit_into(&mut changes);
        }

        let (_, allocs) = count_allocs(|| {
            for i in 0..64u16 {
                let row = store.try_row::<TextInput>(node).expect("row");
                std::hint::black_box((
                    row.value(),
                    row.placeholder(),
                    row.pattern(),
                    row.multiline(),
                    row.secure(),
                    row.read_only(),
                    row.required(),
                    row.input_kind(),
                    row.input_mode(),
                    row.autofill(),
                    row.min_length(),
                    row.max_length(),
                    row.listeners(),
                ));
                let mut tx = store.tx();
                let edit = tx
                    .edit::<TextInput>(node)
                    .read_only(i % 2 == 0)
                    .secure(i % 3 == 0)
                    .min_length(Some(i))
                    .max_length(Some(i + 10));
                if i % 2 == 0 {
                    edit.listen(TextInputEvent::Submit);
                } else {
                    edit.unlisten(TextInputEvent::Submit);
                }
                tx.commit_into(&mut changes);
            }
        });
        assert_eq!(allocs, 0, "steady-state TextInput row reads/writes must allocate 0 times");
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
