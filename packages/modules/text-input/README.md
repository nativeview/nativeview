<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-text-input`

[![crates.io](https://img.shields.io/crates/v/nativeview-text-input.svg)](https://crates.io/crates/nativeview-text-input)
[![docs.rs](https://docs.rs/nativeview-text-input/badge.svg)](https://docs.rs/nativeview-text-input)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/text-input) · [API Reference](https://docs.rs/nativeview-text-input) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/text-input)

Cross-platform text input schema (`nv.text_input`), keyboard and autofill hints, UTF-8
selection coordinates, IME events, and inline styled spans for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-text-input` defines the published [`TextInput`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInput) table, [`TextInputEvent`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInputEvent) ABI enum,
[`InputKind`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=InputKind), [`InputMode`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=InputMode), and [`AutofillHint`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=AutofillHint) vocabularies, [`TextSelection`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextSelection) helpers, and
[`TextInputSpans`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInputSpans) flat resources consumed by the Web, Skia, Apple (AppKit/UIKit/SwiftUI),
Android (Views/Compose), Windows, GTK4, Qt, and Flutter leaves. Centralizing
[`is_password_input`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=is_password_input) and [`effective_multiline`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=effective_multiline) keeps masking, multiline layout, and IME
semantics identical across every backend.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-text-input-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-text-input-light.svg">
  <img alt="nativeview-text-input Editing, IME, and Password Masking" src="https://nativeview.org/assets/docs/module-text-input-light.svg">
</picture>

## Quick Start

Populate a [`TextInput`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInput) row inside a `NodeStore`, verify password/multiline rules, and emit
[`TextInputEvent`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=TextInputEvent) records into an [`EventBatchBuf`](https://docs.rs/nativeview-text-input/latest/nativeview_text_input/?search=EventBatchBuf):

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_text_input::{
    effective_multiline, is_password_input, AutofillHint, InputKind, InputMode, TextInput,
    TextInputEvent, TextInputEventBufExt,
};

fn main() {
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
}
```

## Supported Platforms

Backed by native controls and custom renderers across Web (`<input>`/`<textarea>`), Skia
(`cosmic-text`), Apple (`NSTextField`/`UITextField`/SwiftUI), Android (`EditText`/Compose),
Windows (`EDIT`/`RICHEDIT50W`), Linux GTK4 (`GtkEntry`/`GtkTextView`), Qt (`QLineEdit`/`QQuickItem`),
Flutter (`EditableText`), and headless Rust/`NodeStore` tests.

## Guides

See the full app-developer guides at
[nativeview.org/docs/modules/text-input](https://nativeview.org/docs/modules/text-input)
(field configuration, password rules, UTF-8/UTF-16 selection, IME composition, styled spans,
and headless testing).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
