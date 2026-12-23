# Block Editor & Shared Rich Text

> **Status:** Proposed
> **Scope:** `packages/core/crdt` (text sequence), `packages/framework/sync*` (rooms), new `packages/framework/editor`, `packages/modules/text-input` (peer carets), `packages/framework/markdown` (shared editing state)
> **Backlog:** WYSIWYG / Block Rich-Text Editor

---

## 1. Problem

NVE can edit plain text (`TextInput`), Markdown source (`MarkdownInput`), and code (`CodeEditor`). It cannot edit a formatted document, and two people cannot edit the same text: `SyncDoc` holds registers, lists, sets, and counters, so a string is replaced as a whole by the last writer.

Document workspaces need both at once: several people write together, comments hang on single phrases, an assistant proposes changes, and the result goes back into a Word file paragraph by paragraph. Notes, issue trackers, and CMS apps need subsets of the same primitives.

### What exists

| Piece | Location | Use here |
| :-- | :-- | :-- |
| Native multi-line input with IME, selection, autofill, accessibility on every host | `packages/modules/text-input` | the editing surface of one block |
| Styled spans inside that input: color, background, weight, italic, underline, strikethrough, monospace | `text-input/src/spans.rs` | inline marks, suggestions, highlights |
| Controlled-text echo handling | `text-input/src/controlled.rs` | remote edits while the user types |
| Undo grouping, shortcuts, mentions, IME guards, selection restore | `packages/framework/markdown/src/editor` | extract, share, stop owning it in `markdown` |
| Version vectors, HLC, `RgaList`, `NvCrdtDelta` wire | `packages/core/crdt` | extend with a text sequence |
| Rooms, per-record authorization, presence | `packages/framework/sync` | transport, permissions, peer selections |

## 2. Decisions

### 2.1 One native input per block

A document is an ordered list of blocks; each text block is one `TextInput`. The alternative is one custom surface for the whole document (`contenteditable` on Web, custom text layout elsewhere).

| | One input per block | One surface per document |
| :-- | :-- | :-- |
| IME, dictation, spell check, autocorrect, screen readers | the platform's own | rebuilt per platform |
| Hosts to extend | small additions to nine existing leaves | nine new editors |
| Long documents | mount visible blocks only | needs its own virtualization |
| Selection across blocks | must be built (§ 4.3) | native on Web only |
| Mixed font sizes inside one paragraph | not supported | possible |

One input per block wins on every host except for cross-block selection, which § 4.3 covers. Font size belongs to the block type.

### 2.2 The text CRDT extends `nativeview-crdt`

`loro` 1.21.2 was tested as the alternative. Its merge behavior is good: concurrent inserts both survive, overlapping marks compose, and undo reverts only the local user's edits. It is not adopted as a dependency:

- **Size.** Its published web build (`loro-crdt` 1.21.2, `loro_wasm_bg.wasm`, with JS bindings compiled in) is 2,460 KB raw and 815 KB with Brotli 11. The production budget for a whole NVE web app is 240 KB (`docs/research/wasm-size/toolchain.md`).
- **Two systems.** It brings its own version vector, wire format, snapshot format, and peer model. `RoomPolicy::validate_record` authorizes every record today; opaque `loro` updates would bypass it.
- **Need.** With one text per block, sequences are short. The hard part of a general text CRDT, very long texts with long histories, does not arise.

`loro` stays a **dev-dependency oracle**: randomized concurrent edits must converge in our type, and no inserted character may be lost or duplicated where `loro` keeps it once. Interleaving order may differ.

### 2.3 Typing merges, rewriting does not

Measured with `loro`; any character-wise merge behaves this way. Two people change the sentence “Payment is due within 14 days.”:

```text
A: Payment is due within 30 days.
B: Payment is due within 7 working days.
merged: Payment is due within 307 working days.
```

The result converges, and nobody wrote it. In a contract that is worse than a conflict. So the model has two kinds of edit:

- **Typing** (insert, delete, mark) merges by character.
- **Rewriting** (paste over a selection, an assistant's proposal, find and replace) carries the version of the block it was based on. If someone else changed that range since, both versions are kept as alternatives and the UI asks.

## 3. Model

### 3.1 `nativeview_crdt::TextSeq`

- Run-length encoded sequence: consecutive characters typed by one peer share one node and one id range. No per-character heap allocation.
- Deleted runs keep ids, not text.
- `mark(range, kind, value)` anchors both ends to character ids with an `expand` rule per kind: bold grows when typing at its end, a link or comment does not.
- `anchor(offset, bias) -> TextAnchor` and `resolve(TextAnchor) -> Option<offset>`: stable positions for comments, peer carets, and external references. An anchor whose text is gone reports that and yields the nearest position.
- Offsets are UTF-8 bytes on character boundaries, as in `TextSelection`. Grapheme rules belong to the editor.
- `CrdtRecord` gains text insert, delete, and mark records, so rooms, deltas, digests, and `validate_record` work unchanged.

### 3.2 `nativeview-editor`

```text
Doc     = ordered blocks (RgaList) + document attributes
Block   = id, kind, attributes, TextSeq | atom
Kind    = open set registered by the app: paragraph, heading, list item, quote, code, image, …
Command = pure function (Doc, Selection) -> Transaction
```

- **Commands are the only way to change a document**: keyboard, toolbar, assistant, and remote control call the same ones. A transaction reports what it touches, so an app can refuse or review it.
- **Suggestion**: a transaction that is stored and shown but not applied, with author and base version. Accept, reject, or keep both.
- **Origin**: every run knows its author, so “written by the assistant, not reviewed” can be rendered and cleared.
- **Undo** reverts the local user's transactions in place, never someone else's text.
- Block kinds state what they allow. An unknown kind from a newer peer is kept and shown as locked, never dropped.

## 4. Editing surface

### 4.1 Between blocks

Enter splits, Backspace at the start joins, arrows and Home/End cross blocks at the same horizontal position, Tab indents lists. During IME composition no structural command runs and remote edits to that block wait.

### 4.2 Peer carets and highlights

`TextInput` gains one resource listing decorations: a caret or range, color, and label. Every leaf paints it over its own text geometry. App highlights such as a comment or a source link are spans with a key, and pointer events report that key.

### 4.3 Selection across blocks

A drag or Shift+Arrow leaving a block turns the selection into a document selection from anchor to anchor. The editor draws it, takes over copy, cut, delete, typing, and marks, and returns to native selection when it collapses into one block. Touch uses block handles.

### 4.4 Clipboard

Copy writes HTML, Markdown, and plain text. Paste maps known HTML to registered kinds, strips the rest, and never runs markup. Hidden text in pasted content is dropped and reported.

## 5. Word files (separate module)

Paragraph-level editing of existing `.docx` files belongs in its own module next to `nativeview-document-extract`. A trial with 19 public forms and contracts used `docxee` 0.1.1: 837 tracked replacements changed only `word/document.xml`, rejecting them restored the original text in every file, and edits that would cut a bookmark, field, or hyperlink were refused with a reason. Missing there: comments, headers, footnotes, and tracked paragraph insertion. Files were checked structurally and with macOS text import, not in Microsoft Word.

## 6. Slices

Each lands on its own with tests, docs, and a live check.

| # | Slice | Done when |
| --: | :-- | :-- |
| 1 | `TextSeq`, anchors, marks, records, wire | random concurrent histories converge under reordering and duplication; `loro` oracle agrees on surviving text; warm insert allocates nothing; benchmark against `RgaList<char>` |
| 2 | Text slots in `SyncDoc`, rooms, `use_synced_text` | two clients over `MemorySyncHub` with loss and delay; a rejected record rolls back locally |
| 3 | Shared editing state moved out of `markdown` | `MarkdownInput` behaves as before on top of it; no second copy |
| 4 | `nativeview-editor` model: blocks, commands, undo, suggestions, rewrite rule | headless tests for every command at block edges, with emoji, combining marks, RTL |
| 5 | `BlockEditor` on Web and Skia: structure keys, toolbar, clipboard | live check including IME (Japanese, German dead keys), VoiceOver, 300 blocks |
| 6 | Peer carets and decorations on every leaf | live check on each locally runnable host |
| 7 | Cross-block selection, touch handles | live check with mouse, keyboard, and touch |
| 8 | Slash menu, mentions, tables, images, Markdown round trip | backlog entry closed |

## 7. Rejected

- **`contenteditable` on Web:** the browser owns the DOM the backend must own (ADR-019), and no other host benefits.
- **Markdown as the stored format:** loses author, anchors, and block identity. It stays an import and export format.
- **Operational transformation:** needs a central order for every keystroke and does not work offline.
