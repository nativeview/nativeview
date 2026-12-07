<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-text-input`

[![crates.io](https://img.shields.io/crates/v/nativeview-text-input.svg)](https://crates.io/crates/nativeview-text-input)
[![docs.rs](https://docs.rs/nativeview-text-input/badge.svg)](https://docs.rs/nativeview-text-input)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-text-input) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/text-input)

Cross-platform text input schema (`nv.text_input`) and keyboard/autofill hints for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-text-input` defines the published [`TextInput`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInput) table, [`TextInputEvent`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInputEvent) ABI enum,
and zero-allocation [`InputKind`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=InputKind), [`InputMode`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=InputMode), and [`AutofillHint`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=AutofillHint) vocabularies consumed by
the Skia, Web, Apple, Android, GTK, Qt, Windows, and Flutter text-input leaves. Centralizing
the single password rule ([`is_password_input`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=is_password_input)) and multiline rule ([`effective_multiline`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=effective_multiline))
keeps security and IME semantics identical across every backend.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-text-input-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-text-input-light.svg">
  <img alt="nativeview-text-input Editing, IME, and Password Masking" src="https://nativeview.org/assets/docs/module-text-input-light.svg">
</picture>

## Quick Start

Populate a [`TextInput`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInput) row inside a `NodeStore`, enforce password/multiline rules, and emit
[`TextInputEvent`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInputEvent) records into an [`EventBatchBuf`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=EventBatchBuf):

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_text_input::{
    effective_multiline, is_password_input, AutofillHint, InputKind, InputMode, TextInput,
    TextInputEvent, TextInputEventBufExt,
};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);
tx.edit::<TextInput>(node)
    .placeholder("Passphrase")
    .secure(true)
    .multiline(true) // Ignored because secure password inputs stay single-line.
    .input_kind(InputKind::Password)
    .input_mode(InputMode::Text)
    .autofill(Some(AutofillHint::CurrentPassword))
    .listen(TextInputEvent::Change)
    .listen(TextInputEvent::Submit);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<TextInput>(node).expect("text input row");
assert!(is_password_input(row));
assert!(!effective_multiline(row));

let mut events = EventBatchBuf::new();
events.push_text_change(SurfaceId::ROOT, node, TimestampUs(100), "secret");
assert!(!events.is_empty());
```

## Key Types & Functions

- [`TextInput`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInput) & [`TextInputValue`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInputValue) — published sparse `nv.text_input` table inheriting typography.
- [`TextInputEvent`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInputEvent), [`TextInputEventBufExt`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInputEventBufExt), & [`text_input_event`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=text_input_event) — typed change, submit,
  and IME composition events.
- [`hints`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=hints) ([`InputKind`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=InputKind), [`InputMode`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=InputMode), [`AutofillHint`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=AutofillHint)) — zero-allocation mappings to
  WHATWG HTML, Apple UIKit/AppKit, and Android keyboard/autofill identifiers.
- [`is_password_input`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=is_password_input) & [`effective_multiline`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=effective_multiline) — canonical cross-backend security/layout predicates.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
