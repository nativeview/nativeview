//! Standalone `nv.text_input` capability module: [`TextInput`], [`TextInputEvent`],
//! [`InputKind`], [`InputMode`], and [`AutofillHint`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod input_hints;

use nativeview_abi::{
    EventBatchBuf, EventEnum, EventFlags, Key64, NodeId, NvAbi, SurfaceId, TimestampUs,
    ValidatedEvent,
};
use nativeview_store::{NvTable, Str, Transaction};

pub use input_hints::{AutofillHint, InputKind, InputMode};

/// Events emitted by the [`TextInput`] table (`nv.text_input`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvTextInputEvent", c_prefix = "NV_TEXT_INPUT_EVENT_")]
pub enum TextInputEvent {
    Change = 0,
    Submit = 1,
    CompositionStart = 2,
    CompositionUpdate = 3,
    CompositionEnd = 4,
}

/// Text input field (`nv.text_input`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.text_input",
    storage = "sparse",
    flags = "publish | no_inline_context | inherits_typography",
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
    /// Explicit controlled-input reset generation counter (`0` = default / normal sync; bump to
    /// force native hosts to reset displayed text even when `value` matches the prior value).
    #[effect(paint)]
    pub value_gen: u32,
}

/// Owned value-keyed snapshot for writing a [`TextInput`] row through `nativeview_dioxus::table_attr`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextInputRow {
    pub value: String,
    pub placeholder: String,
    pub pattern: String,
    pub multiline: bool,
    pub secure: bool,
    pub read_only: bool,
    pub required: bool,
    pub input_kind: InputKind,
    pub input_mode: InputMode,
    pub autofill: Option<AutofillHint>,
    pub min_length: Option<u16>,
    pub max_length: Option<u16>,
    pub value_gen: u32,
}

impl TextInputRow {
    /// Writes every data field of `row` onto `node`'s [`TextInput`] row inside `tx`.
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) {
        tx.edit::<TextInput>(node)
            .value(&row.value)
            .placeholder(&row.placeholder)
            .pattern(&row.pattern)
            .multiline(row.multiline)
            .secure(row.secure)
            .read_only(row.read_only)
            .required(row.required)
            .input_kind(row.input_kind)
            .input_mode(row.input_mode)
            .autofill(row.autofill)
            .min_length(row.min_length)
            .max_length(row.max_length)
            .value_gen(row.value_gen);
    }
}

/// Extension helpers for emitting [`TextInputEvent`] records into an [`EventBatchBuf`].
pub trait TextInputEventBufExt {
    fn push_text_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    );
    fn push_submit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    );
    fn push_composition(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: TextInputEvent,
        text: &str,
    );
}

impl TextInputEventBufExt for EventBatchBuf {
    #[inline]
    fn push_text_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    ) {
        self.push_event_text(
            TextInput::KEY,
            surface,
            node,
            timestamp,
            TextInputEvent::Change,
            EventFlags::EMPTY,
            [0; 6],
            text,
        );
    }

    #[inline]
    fn push_submit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    ) {
        self.push_event_text(
            TextInput::KEY,
            surface,
            node,
            timestamp,
            TextInputEvent::Submit,
            EventFlags::EMPTY,
            [0; 6],
            text,
        );
    }

    #[inline]
    fn push_composition(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: TextInputEvent,
        text: &str,
    ) {
        self.push_event_text(
            TextInput::KEY,
            surface,
            node,
            timestamp,
            event,
            EventFlags::EMPTY,
            [0; 6],
            text,
        );
    }
}

/// Decodes a [`ValidatedEvent`] as a [`TextInputEvent`] when its table key is [`TextInput::KEY`].
#[inline(always)]
pub fn text_input_event(ev: &ValidatedEvent<'_>) -> Option<TextInputEvent> {
    ev.as_event(TextInput::KEY)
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

const _: () = assert!(TextInput::DESC.key.0 == Key64::of("nv.text_input").0);
const _: () = assert!(TextInput::DESC.words() == 13);
const _: () = assert!(TextInput::DESC.events_word == 0);
const _: () = assert!(TextInput::DESC.fields.len() == 13);
const _: () = assert!(
    (TextInput::DESC.flags & nativeview_abi::table::table_flags::INHERITS_TYPOGRAPHY) != 0
);
const _: () = assert!(core::mem::size_of::<TextInputEvent>() == 1);
const _: () = assert!(TextInputEvent::COUNT == 5);
const _: () = assert!(TextInputEvent::EVENT_SET.flags);

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::schema::NvEnumSchema;
    use nativeview_abi::{EventId, EventSet, ValidatedEvents};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_test_support::count_allocs;

    nativeview_test_support::install_counting_allocator!();

    #[test]
    fn text_input_table_key_words_defaults_and_roundtrip() {
        assert_eq!(TextInput::DESC.name, "nv.text_input");
        assert_eq!(TextInput::DESC.key, Key64::of("nv.text_input"));
        assert_eq!(TextInput::DESC.words(), 13);
        assert_eq!(TextInput::DESC.events_word, 0);
        assert_eq!(TextInput::DESC.realization_priority, 40);
        assert_ne!(
            TextInput::DESC.flags & nativeview_abi::table::table_flags::INHERITS_TYPOGRAPHY,
            0
        );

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
                ("value_gen", 12, 0, 32),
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
    fn text_input_row_write_and_event_batch_roundtrip() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let row = TextInputRow {
            value: "seed".to_owned(),
            placeholder: "Type".to_owned(),
            pattern: "[a-z]+".to_owned(),
            multiline: true,
            secure: false,
            read_only: true,
            required: true,
            input_kind: InputKind::Search,
            input_mode: InputMode::Search,
            autofill: Some(AutofillHint::Username),
            min_length: Some(1),
            max_length: Some(64),
            value_gen: 7,
        };
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            TextInputRow::write(&mut tx, n, &row);
            tx.commit_into(&mut changes);
            n
        };
        let r = store.try_row::<TextInput>(node).expect("row");
        assert_eq!(r.value(), "seed");
        assert_eq!(r.placeholder(), "Type");
        assert_eq!(r.pattern(), "[a-z]+");
        assert!(r.multiline());
        assert!(!r.secure());
        assert!(r.read_only());
        assert!(r.required());
        assert_eq!(r.input_kind(), InputKind::Search);
        assert_eq!(r.input_mode(), InputMode::Search);
        assert_eq!(r.autofill(), Some(AutofillHint::Username));
        assert_eq!(r.min_length(), Some(1));
        assert_eq!(r.max_length(), Some(64));
        assert_eq!(r.value_gen(), 7);
        assert!(store.inherits_typography_slots().contains(TextInput::slot()));

        // Wire & FFI event batch round-trip for Change / Submit / Composition*.
        let mut buf = EventBatchBuf::new();
        buf.push_text_change(SurfaceId::ROOT, node, TimestampUs(10), "hello");
        buf.push_submit(SurfaceId::ROOT, node, TimestampUs(20), "hello");
        buf.push_composition(SurfaceId::ROOT, node, TimestampUs(30), TextInputEvent::CompositionStart, "ni");
        buf.push_composition(SurfaceId::ROOT, node, TimestampUs(40), TextInputEvent::CompositionUpdate, "nihao");
        buf.push_composition(SurfaceId::ROOT, node, TimestampUs(50), TextInputEvent::CompositionEnd, "你好");
        let wire = buf.to_wire_bytes();
        let decoded = EventBatchBuf::decode_wire(&wire).expect("decode");
        let raw = decoded.as_raw_batch();
        // SAFETY: `decoded` stays alive for `view`.
        let view = unsafe { ValidatedEvents::try_from_raw(raw) }.expect("validate");
        assert_eq!(view.len(), 5);
        assert_eq!(text_input_event(&view.get(0).unwrap()), Some(TextInputEvent::Change));
        assert_eq!(view.get(0).unwrap().text(), "hello");
        assert_eq!(text_input_event(&view.get(1).unwrap()), Some(TextInputEvent::Submit));
        assert_eq!(text_input_event(&view.get(2).unwrap()), Some(TextInputEvent::CompositionStart));
        assert_eq!(text_input_event(&view.get(3).unwrap()), Some(TextInputEvent::CompositionUpdate));
        assert_eq!(text_input_event(&view.get(4).unwrap()), Some(TextInputEvent::CompositionEnd));
        assert_eq!(view.get(4).unwrap().text(), "你好");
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
                    row.value_gen(),
                    row.listeners(),
                ));
                let mut tx = store.tx();
                let edit = tx
                    .edit::<TextInput>(node)
                    .read_only(i % 2 == 0)
                    .secure(i % 3 == 0)
                    .min_length(Some(i))
                    .max_length(Some(i + 10))
                    .value_gen(u32::from(i));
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
        assert_eq!(TextInputEvent::SCHEMA.name, "NvTextInputEvent");
        assert_eq!(TextInputEvent::SCHEMA.c_prefix, Some("NV_TEXT_INPUT_EVENT_"));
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
