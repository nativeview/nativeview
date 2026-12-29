<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-editor`

[![crates.io](https://img.shields.io/crates/v/nativeview-editor.svg)](https://crates.io/crates/nativeview-editor)
[![docs.rs](https://docs.rs/nativeview-editor/badge.svg)](https://docs.rs/nativeview-editor)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-editor) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/editor)

Headless model of a collaborative block editor (`nativeview-editor`).

A document is a list of blocks: paragraphs, headings, list items, images. Several people edit it
at once in a [`nativeview_sync`](https://docs.rs/nativeview-sync/latest/nativeview_sync/) room. This crate has the blocks, the commands, and undo; it draws
nothing.

# Blocks are cut out of texts

A block does not own its text. It shows one or more [`Segment`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Segment)s of shared texts, and text never
moves from one place to another:

- **Splitting** inserts one separator character. Somebody who types in the rear part at the same
  moment types in the rear block.
- **Joining** says that a segment continues the block before it.
- **Moving** gives a block a new slot. The old one stays as a gap, so what followed the block
  stays where it was.

All of that is written to a log ([`Entry`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Entry)) that only grows. [`Structure`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Structure) is computed from the
log and the texts, so everybody who has the same entries sees the same blocks, and every segment
is in exactly one of them.

# Typing merges, rewriting does not

Replacing a passage as a whole ([`Editor::rewrite`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Editor%3A%3Arewrite)) names the passage as its author saw it
([`Editor::passage`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Editor%3A%3Apassage)). If somebody changed it in the meantime, the block has an
[`OpenPassage`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=OpenPassage) with all versions, and a person chooses ([`Editor::choose`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Editor%3A%3Achoose)).

A [`Suggestion`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Suggestion) is made of proposed units that everybody sees and that wait for a decision
([`Editor::suggest`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Editor%3A%3Asuggest), [`Editor::accept`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Editor%3A%3Aaccept), [`Editor::decline`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Editor%3A%3Adecline), [`Editor::withdraw`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Editor%3A%3Awithdraw)).
[`Schema::with_origin`](https://docs.rs/nativeview-editor/latest/nativeview_editor/?search=Schema%3A%3Awith_origin) keeps track of text that a program wrote and nobody has checked yet.

# Example

```rust
use nativeview_editor::{BlockContent, Editor, Position, Schema};
use nativeview_sync::{RoomId, StateKey, SyncClient, SystemSyncRandom};

let schema = Schema::new().with("paragraph", BlockContent::Text);
let mut client = SyncClient::new(RoomId::of("notes"), &SystemSyncRandom)?;
let mut editor = Editor::new(StateKey::of("notes.body"), schema);

let first = editor.insert_block(&mut client, 0, None, "paragraph", "Hello world")?;
editor.split(&mut client, 0, Position::new(first, 6), None)?;
let texts = |client: &SyncClient, editor: &Editor| -> Vec<String> {
    let structure = editor.structure(client.doc());
    structure.blocks.iter().map(|b| b.text(client.doc())).collect()
};
assert_eq!(texts(&client, &editor), ["Hello ", "world"]);
editor.undo(&mut client, 0)?;
assert_eq!(texts(&client, &editor), ["Hello world"]);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
