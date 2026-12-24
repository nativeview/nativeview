# Block Editor & Shared Rich Text

> **Status:** Slices 1 and 2 built, the rest proposed
> **Scope:** `packages/core/crdt` (text sequence), `packages/framework/sync*` (rooms), new `packages/framework/editor`, `packages/modules/text-input` (peer carets), `packages/framework/ui/src/text_editing` (shared editing state)
> **Backlog:** WYSIWYG / Block Rich-Text Editor

---

## 1. Problem

NativeView can edit plain text (`TextInput`), Markdown source (`MarkdownInput`), and code (`CodeEditor`). It cannot edit a formatted document, and two people cannot edit the same text: `SyncDoc` holds registers, lists, sets, and counters, so a string is replaced as a whole by the last writer.

Document workspaces need both at once: several people write together, comments hang on single phrases, an assistant proposes changes, and the result goes back into a Word file paragraph by paragraph. Notes, issue trackers, and CMS apps need subsets of the same primitives.

### What exists

| Piece | Location | Use here |
| :-- | :-- | :-- |
| Native multi-line input with IME, selection, autofill, accessibility on every host | `packages/modules/text-input` | the editing surface of one block |
| Styled spans inside that input: color, background, weight, italic, underline, strikethrough, monospace | `text-input/src/spans.rs` | inline marks, suggestions, highlights |
| Controlled-text echo handling | `text-input/src/controlled.rs` | remote edits while the user types |
| Undo grouping, shortcuts, mentions, IME guards, selection restore | `nativeview_ui::text_editing` (`packages/framework/ui`) | reuse |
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

`TextEditorState` keeps snapshots of a value only this editor changes, and forgets them when the value changes from outside. A block shows a text others edit too, so `BlockEditor` (slice 5) connects the input to ranges and to the history of `nativeview-editor` instead.

One input per block wins on every host except for cross-block selection, which § 4.3 covers. Font size belongs to the block type.

**On Web, the input of a block is an element inside one shared editing region**, not a `<textarea>`. The model stays the same, one `TextInput` per block. A `<textarea>` cannot draw bold letters, so formatted text had to be drawn behind an invisible one, and bold letters are wider. Measured with a sentence of 161 characters, 58 of them formatted, at 16 px and 420 px width (Chrome 159 and WebKit):

| Formatting | Caret off by up to | Characters on another line |
| :-- | --: | --: |
| bold | 92 to 96 px | 22 |
| monospace | 205 to 208 px | 50 to 51 |
| italic | 0 to 4 px, by font | 0 |

| | `<textarea>`, bold imitated by an outline | an editing region per block | one editing region, blocks inside |
| :-- | :-- | :-- | :-- |
| Letters | not the real bold face, no monospace | real | real |
| Dragging, Shift+Arrow across blocks | rebuilt | stops at the block's edge, rebuilt | the browser's own |
| Backspace at the start, Enter, typing over several blocks | rebuilt | rebuilt | one cancelable event with the exact range |
| Input method over several blocks | rebuilt | rebuilt | needs the selection resolved at `compositionstart`, else the browser merges the blocks |

The last column is built, on these terms:

- **The model writes, the browser does not.** Every event that can be canceled is canceled and becomes a command; what decides is `event.cancelable`, not the name of the input type.
- **Composition is the usual case, not the exception**: keyboards on Android compose nearly every word. The text being composed belongs to the browser until `compositionend`; then the model holds again. This is the only exception to the rule that the backend owns the DOM.
- **Others write too**: spell checkers, translators, dictation. A change to the text of a block is taken over as typing; anything else is restored from the model.
- **The form of a field is fixed when it is mounted.** Fields that may carry spans take the new form, also single-line ones; `<input>` and `<textarea>` stay for plain text, passwords, and autofill. A first bold word must not replace the element that has the focus.
- **All blocks stay mounted**, so that find in page, printing, "Select all", and screen readers work by themselves.

### 2.2 The text CRDT extends `nativeview-crdt`

`loro` 1.21.2 was tested as the alternative. Its merge behavior is good: concurrent inserts both survive, overlapping marks compose, and undo reverts only the local user's edits. It is not adopted as a dependency:

- **Size.** Its published web build (`loro-crdt` 1.21.2, `loro_wasm_bg.wasm`, with JS bindings compiled in) is 2,460 KB raw and 815 KB with Brotli 11. The production budget for a whole NativeView web app is 240 KB (`docs/research/wasm-size/toolchain.md`).
- **Two systems.** It brings its own version vector, wire format, snapshot format, and peer model. `RoomPolicy::validate_record` authorizes every record today; opaque `loro` updates would bypass it.
- **Need.** Texts stay short (§ 3.3). The hard part of a general text CRDT, very long texts with long histories, does not arise.

`loro` is the **oracle of a separate test crate** (`packages/core/crdt/oracle`, a workspace of its own, so its 130 packages stay out of the main lock file and build). Randomized concurrent edits run in both: every character that survives in one survives exactly once in the other. Interleaving order may differ.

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

Built in `packages/core/crdt/src/text/`.

- **Order: Fugue** (Weidner and Kleppmann 2023, arXiv:2305.00583) in its tree form: a character hangs left or right below another one, siblings are ordered by id. `RgaList` only knows "insert after X" and mixes two runs typed backwards at one place. The tree form needs one parent per insert instead of two origins, and the order is a pure function of the set of inserts, so replicas agree whatever the delivery order.
- **Runs.** Consecutive characters of one peer share one run and one id range (`(peer, seq)`, one number per `char`). The visible text is one `String`; typing extends a run in place and allocates nothing.
- **Deleting hides, it does not remove.** Deleted characters keep their ids, their text, and everything anchored to them. A log of delete operations, run-length encoded for key repeat, records who deleted what. A character is visible while no effective delete covers it; every run counts the deletes that do.
- `mark(range, kind, value)` anchors both ends to characters (Peritext). The author's `MarkExpand` rule decides which edge of a character an end sticks to, so replicas need no table of kinds: bold grows when typing at its end, a link or comment does not. The later mark of a kind wins; `None` clears.
- `anchor(offset, bias)` and `resolve(anchor)`: stable positions. An anchor whose character was deleted says so (`gone`) and yields the place where it was.
- Offsets are UTF-8 bytes on character boundaries, as in `TextSelection`. Grapheme rules belong to the editor.
- **Any order, any number of times.** An operation waits, within fixed limits, for the characters it refers to.
- **Changes are ranges.** `apply` reports splices and formatting ranges, never the whole text.
- **`TakeBack` switches deletes and marks off and on again.** It names the operations and, for deletes, the characters. Everyone has one say per operation, the latest one of each person counts, and an operation somebody has taken back has no effect. There are no undone undos to follow and no cycles, and the result does not depend on the order of arrival.
- **Undo** (`revert`, `TextHistory`) takes a delete or mark back; undoing an insert deletes it, redoing that takes the delete back. Characters return as what they were: ids, author, place, comments. Two people who undo the same delete get the text once, and what others typed, deleted, or formatted inside it meanwhile stays. `TextHistory<K>` spans any number of texts, so one undo can cover several blocks. One undo is one step, even when nothing visible comes of it. If somebody else has brought the text back in the meantime, redoing the delete deletes it anew.
- **One history for texts and structure** (`History<E>` in `crdt/src/history.rs`). It knows which operations made each step. A refused edit leaves the history and ends the running step, so typing on does not join an older one. A refused undo did not happen: the step is back where it was, below whatever was done since.
- **A statement replaces the earlier one** of the same person about the same characters (`settle`), so undoing and redoing a thousand times leaves one. The own replica keeps the earlier one until the room has judged the later.
- **Statements about operations that have not arrived** are kept by whose operations they are, at most 64 per author.
- **Bringing back what someone else deleted** (`deletions`, `restore`) is the same operation with foreign targets, so a room policy sees whose delete and which characters it is about.
- **Deleted characters travel without their text**, as `Withheld` ids. The room keeps the text and hands it out when the characters become visible again, so whoever joins later learns that something was deleted there, not what. That holds as soon as the room has the delete, also while both still wait for something that got lost. Whoever saw it keeps it. `delta_since` is this form; `full_delta_since` has the text as well and is for storage and for other servers of the same room.
- **A lost delivery is made up for.** A client whose characters are back but still have no text reports a version from before them, so the next catch-up contains them.
- **Text its author deleted before anyone saw it** stays with the author. If they want it back, the `TakeBack` carries it (`fill`), for characters the statement is about and the room has no text for. Nobody else can supply it, and the room keeps its own words for characters it knows.
- **Refused operations are retracted, not undone** (`retract`): exact, without a copy of the text up front.
- `CrdtRecord::Text` carries insert, delete, mark, and take-back operations in the existing `NvCrdtDelta`.

**Base of an edit** (for § 2.3): `passage(range)` describes what a passage says: the ids of its visible characters, their formatting, and the characters right next to it. `passage_state(passage)` compares it with now and has three answers: the same, changed, and **changed at the edge**, when the passage says the same but something was typed or deleted directly next to it. "14" with a "0" typed behind it is no longer "14", so a rewrite treats a changed edge like a change. A version vector cannot answer this: it says what has arrived, not what was visible. Text that arrived but still waited, a refused operation, and a delete that was taken back all make the two differ.

**Rejected: undo inserts the text again.** Restored characters then have new ids. Two people who undo the same delete get the text twice, an offline edit inside it lands beside it, comments and authors are lost, and older undo steps need a table of moved ids.

### 3.2 Texts in rooms

Built in `packages/framework/sync` (`doc/text.rs`, `client/text.rs`, `room/text.rs`, `room/refusals.rs`, `runtime/text.rs`) and `packages/framework/sync-view/src/text_hook.rs`.

- **One id per character.** A text record takes a range of its author's sequence numbers, so gap tracking works on ranges. Typing that was not sent yet joins the last record.
- **Refusal.** The author retracts exactly the refused operation. If accepted text hangs below refused text, the room keeps the refused ids as an invisible placeholder and sends it along; it creates one only when something accepted refers to it, so a peer without write permission leaves no trace.
- **One verdict.** The room judges every operation once, even when it arrives again inside a larger catch-up record. It repeats its refusals whenever the author asks for a catch-up.
- **Text typed and deleted before it was sent** never leaves the client, online or offline, unless its author undoes the delete later.
- **Nobody decides about text that does not exist yet.** The room refuses a delete of characters, or a statement about a delete, that it has never seen. Only an author's own operations may overtake each other and wait.
- **Starting again without local state.** `JoinRoom` carries the highest number the client ever sent. If the room knows a higher one, the peer lost its state: the room closes the gaps nobody can fill any more, and the client renumbers what it did before joining, which nobody has seen yet. A new peer id per start would avoid the renumbering, but every start would add an entry to all version vectors for good (a join carries at most 4,096), and a person's text would belong to a different author each time.
- **Refused joins** end in `RoomStatus::Refused` with a reason, also when client and room speak different versions: the frame header and the refusal never change their layout. Local edits stay and reach the room if a later join succeeds.
- **Granularity.** A policy judges records, and a paragraph typed offline is one record. Policies decide who may write where; they cannot censor words.
- **Observers** hold a revision. `changes` returns splices and formatting ranges since then, flagged local or remote, or asks for a full read when more than 256 changes were missed.
- **Undo** is one history per room over all its texts (`RoomHandle::edit_text`, `undo_text`), which is what a document of many blocks needs.
- **Selections** are two anchors and a text key (`SyncedSelection`, 42 bytes) inside presence metadata.

### 3.3 `nativeview-editor`

```text
Doc     = segments + document attributes
Segment = a stretch of a text: from its start, or from a separator in it, to the next separator
Block   = a segment that starts a block, and the segments after it that continue it
Kind    = open set registered by the app: paragraph, heading, list item, quote, code, image, …
Command = pure function (Doc, Selection) -> Transaction
```

**Blocks are cut out of texts; they do not own them.** The first draft said "one `TextSeq` per block". Splitting then has to move text from one sequence to another, and somebody may be typing in it. Measured with `TextSeq` on "Hello world", where B splits before "world" while A edits:

| A, at the same time | Tail copied into a new text | Separator in the same text |
| :-- | :-- | :-- |
| types "!" at the end | "Hello !" / "world": wrong block | "Hello " / "world!" |
| deletes "world" | "Hello " / "world": the text is back | "Hello " / "" |
| types "XX" inside "world" | "Hello XX" / "world": wrong block | "Hello " / "woXXrld" |
| types "!" while B joins the blocks | "!" stays behind in a removed block | nothing moves, so it stays in place |

So text never moves. A document has a **log** of structure entries that only grows, and its blocks are a pure function of that log and the texts (`Structure::read`). Everybody with the same entries sees the same blocks, whatever the order of arrival.

- **Split** inserts one separator character. Ids, authors, comments, and undo steps behind it stay valid. Enter at the very end of a block starts a new text instead, so texts stay short. A separator counts even if somebody deletes it: the entry of the split names it, because a deleted character does not tell latecomers what it was.
- **Join** marks the second segment as a continuation of the block before it. It touches no text.
- **Move** gives a block a new slot. The old slot stays as a gap, so whatever followed the block stays where it was.
- **Remove** deletes the characters and hides the block, unless text that somebody typed there at the same time is still visible: then the block stays with it.

**Every segment is in exactly one block, or removed.** That is how the function is built, not a property of well-behaved entries: each segment has one latest word on whether it continues another one, a circle is broken by the later entry giving way, and what cannot be reached from the start of the document comes at its end.

| At the same time | Result |
| :-- | :-- |
| A joins 1+2, B joins 2+3 | one block 1+2+3 |
| A joins 2 to 1, B moves 2 behind 3 and joins it there | 2 is in one of them: the one who said more about it later wins |
| A splits 2, B joins 2 to 1 | 1 + front of 2, then the rear of 2 |
| A moves 2, B splits it | both parts move |
| A removes 2, B splits it | both parts are gone; what B typed stays |
| both split at the same place | an empty block in between: two people pressed Enter |
| A inserts a block behind 2, B splits 2 | it comes behind both parts |

**Between two parts of a joined block** (between "front" and "rear" of "frontrear"), typed text goes to the front part: typing on stays with what it continues. If the block is split there again, it stays in front. Selecting, deleting, and formatting over the seam become one edit per part and are undone as one.

**Undo** of a split says that the rear part continues whatever stands before it; undo of a join parts them; undo of a move returns to the old slot. None of that touches text, so what others typed in the rear part meanwhile stays in place. An entry somebody else has overridden since is left alone, and the step is still used up.

**Identity.** A block is named by the segment it begins with. Splitting leaves the name with the front part; the rear part has a new one and knows what it was split off (`split_from`). After a join, the name of the rear part leads to the block that has its text (`Structure::block_of`), and names it again when they part. One exception: Enter at the very start of a block inserts an empty one in front, so the name stays with the text.

**Entries come from other people's programs.** `Entry::from_value` reads only what an editor could have written: characters and operations that can exist, at most 16,384 runs of them. How many characters a run claims to have costs nothing. Ranks are dense, because whoever writes an entry has seen one with the rank before it, so everything behind a gap of more than 2^20 is left out by every replica alike. A room policy refuses entries it cannot read.

**A text nobody has typed in is an empty text.** Whether a replica has a slot for it depends on what it did itself, for example on typing something there that was refused, and no block may depend on that.

**Why not one sequence for the whole document**, with paragraph characters, as other editors have it? Splitting and joining work the same way. Moving a paragraph is then deleting and inserting it. Measured with `TextSeq`: B moves "Clause two" to the end while A types " applies" behind it. The result is "Intro / applies" + "Clause three / Clause two": the typed word is in a foreign paragraph, and a comment on "Clause" is gone. With slots, the word and the comment move along. Texts are also what a policy, a view, and a late load address, and shorter ones are cheaper.

**Rejected:** copying text (see the table); forwarding old ids to the new text, because every operation, anchor, and undo step would have to ask for the current address, and an operation that arrives late would have to be cut into two.

**Replacing a passage** (`Editor::passage`, `rewrite`; the rule of § 2.3). The new text is a text of its own, and one log entry says which passage it replaces: the characters that were visible when somebody read it, and where the passage began and ended. The old characters are deleted, so nobody has to receive them later. The block reads front, new text, rear, by the same joining as everywhere else. What is typed at either end of the new text belongs to it; so anything that shows up in the old place was put there by somebody who did not know of the rewrite.

That is the test for a conflict, and it needs no clock: another rewrite in effect that shares characters with this one, visible text or a split in the old place, or a delete of its characters that no rewrite accounts for. The place is then an **open passage** (`Block::open`) with every version: each rewrite, and the old passage with what others did to it. None of them is part of the text of the block, so nobody reads "307 working days", and editing across the place is refused until somebody chooses (`Editor::choose`). Choosing and undo work on whole versions. If a rewrite is undone after somebody else has typed into it, their words are a version as well.

| At the same time | Result |
| :-- | :-- |
| A: "14" → "30", B: "14" → "7 working" | within {30 \| 7 working} days |
| A: "14" → "30", B: "14 days" → "a week" | within {30 days \| a week} |
| A: "14" → "30", B types "0" behind "14" | within {30 \| 140} days |
| A: "14" → "30", B deletes "14" | within {30 \| } days |
| A and B write the same | once |
| A and B replace neighboring words | both |

Formatting that somebody puts on the old passage at the same time goes with it.

Rejected: writing the new text into the same sequence. Both versions then stand next to each other as one string until somebody notices, and everything that reads the text without knowing about rewrites shows a sentence nobody wrote.

- **Commands are the only way to change a document**: keyboard, toolbar, assistant, and remote control call the same ones. A transaction reports what it touches, so an app can refuse or review it.
- **Suggestions** (`Editor::suggest`, `accept`, `decline`) are the same entries, marked as not in effect: rewrite a passage, insert blocks, remove a block, change a kind. Everybody sees them with their author, the state of the passage they are about (`Same`, `EdgeChanged`, `Changed`), and what was decided. Each part of a suggestion is decided on its own. Accepting adds an entry that says so, and a change is in effect while one such entry counts: two people who accept at once get it once, and when one of them undoes that, the other's decision stands. Taking an acceptance back never takes the words of others along: a rewrite they have typed into becomes an open passage, and a block they have written in stays. A rewrite can also be accepted next to the old passage (`Keep::Both`). If somebody has changed the passage since, accepting it opens the passage with both versions.
- **Everyone has one say per entry**, as with `TakeBack`: withdrawing an acceptance, and taking the withdrawal back, are statements of one person, and the last one counts.
- **Origin** is formatting, not authorship: a program marks what it writes with a kind of its own (`Schema::with_origin`), and `Block::marked` finds the characters that are still its words. What a person types into them is not marked. The mark stays through splitting, joining, moving, undo, and accepting; a copy keeps it; clearing it means somebody has checked the text.
- **Copy and paste inside a document** (`Fragment`) keep kinds, attributes, origin, and the kinds of formatting the schema names. Comments are not copied: a comment belongs to one place.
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

Paragraph-level editing of existing `.docx` files belongs in its own module next to `nativeview-document-extract`. A trial with 19 public forms and contracts used `docxee` 0.1.1: 837 tracked replacements changed only `word/document.xml`, rejecting them restored the original text in every file, and edits that would cut a bookmark, field, or hyperlink were refused with a reason. Missing there: comments, headers, footnotes, and tracked paragraph insertion. Files were checked structurally and with macOS text import; the most difficult one was also opened in Microsoft Word for Mac, without a repair message.

## 6. Slices

Each lands on its own with tests, docs, and a live check.

| # | Slice | Done when |
| --: | :-- | :-- |
| 1 (built) | `TextSeq`, anchors, marks, undo, records, wire | random concurrent histories converge under reordering and duplication; `loro` oracle agrees on surviving text; warm insert allocates nothing; benchmark against `RgaList<char>` |
| 2 (built) | Text slots in `SyncDoc`, rooms, `use_synced_text`, selections in presence | two clients over `MemorySyncHub` with loss and delay; a rejected record rolls back locally |
| 3 (built) | Shared editing state moved out of `markdown` into `nativeview_ui::text_editing` | `MarkdownInput` behaves as before on top of it; no second copy. A value set from outside begins the undo steps anew, so nobody can undo what others wrote |
| 4 (built) | `nativeview-editor` model: blocks, commands, undo, suggestions, rewrite rule, origin, copies | headless tests for every command at block edges, with emoji, combining marks, RTL |
| 5 | `BlockEditor` on Web and Skia: structure keys, toolbar, clipboard | live check including IME (Japanese, German dead keys), VoiceOver, 300 blocks |
| 6 | Peer carets and decorations on every leaf | live check on each locally runnable host |
| 7 | Cross-block selection, touch handles | live check with mouse, keyboard, and touch |
| 8 | Slash menu, mentions, tables, images, Markdown round trip | backlog entry closed |

## 7. Rejected

- **`contenteditable` as the document on Web**, with the DOM as the source of truth: the browser would decide what the document is. § 2.1 uses the attribute only for input and selection.
- **`EditContext` on Web:** it separates input from the DOM, which is what § 2.1 has to arrange by hand, but only Chromium has it (December 2026).
- **Markdown as the stored format:** loses author, anchors, and block identity. It stays an import and export format.
- **Operational transformation:** needs a central order for every keystroke and does not work offline.
