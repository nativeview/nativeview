# Block Editor & Shared Rich Text

> **Status:** Slices 1 to 4 built, § 3.4 and the rest proposed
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
  Checked with real keyboards on the shape of § 4.3: Japanese on an iPhone (Safari, iOS 27), inside a bold word and over two blocks; HeliBoard on Android (Chrome 124), which composes and corrects every word. Two things follow. Putting the caret into a word already starts a composition there, so changes by others wait only once something was typed. Taking back a correction right after Enter sends text with a line break, which has to become a block again.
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
- **Whether a delete or a mark is in effect** is said by statements (`crdt/src/says.rs`, § 3.4). The text keeps no votes: it looks them up, and counts for every run the deletes that are in effect. So a statement may arrive before what it is about.
- **Undo** deletes the characters a step inserted, and says that everything else it did is not in effect. Characters return as what they were: ids, author, place, comments. Two people who undo the same delete get the text once, and what others typed, deleted, or formatted inside it meanwhile stays. From the second time on, undo and redo only take these statements back or let them count again, so a thousand rounds leave one.
- **One history for texts and lists** (`History` in `crdt/src/history.rs`). One undo is one step and one unit, also when nothing visible comes of it. It knows which operations made each step. A refused edit leaves the history and ends the running step, so typing on does not join an older one. A refused undo did not happen: the step is back where it was, below whatever was done since.
- **Bringing back what someone else deleted** (`deletions`, `SyncClient::restore_text`) is a statement about their delete, so a room policy sees whose delete and which characters it is about.
- **Deleted characters travel without their text**, as `Withheld` ids. The room keeps the text and hands it out when the characters become visible again, so whoever joins later learns that something was deleted there, not what. That holds as soon as the room has the delete, also while both still wait for something that got lost. Whoever saw it keeps it. `delta_since` is this form; `full_delta_since` has the text as well and is for storage and for other servers of the same room.
- **A lost delivery is made up for.** A client whose characters are back but still have no text reports a version from before them, so the next catch-up contains them.
- **Text its author deleted before anyone saw it** stays with the author. If they want it back, it follows in an operation of its own (`TextOp::Fill`), so a rule sees new text wherever it comes from. Nobody else can supply it, and the room keeps its own words for characters it knows.
- **Refused operations are retracted, not undone** (`retract`): exact, without a copy of the text up front.
- `CrdtRecord::Text` carries insert, delete, mark, and fill operations in the existing `NvCrdtDelta`.

**Base of an edit** (for § 2.3): `passage(range)` describes what a passage says: the ids of its visible characters, their formatting, and the characters right next to it. `passage_state(passage)` compares it with now and has three answers: the same, changed, and **changed at the edge**, when the passage says the same but something was typed or deleted directly next to it. "14" with a "0" typed behind it is no longer "14", so a rewrite treats a changed edge like a change. A version vector cannot answer this: it says what has arrived, not what was visible. Text that arrived but still waited, a refused operation, and a delete that was taken back all make the two differ.

**Rejected: undo inserts the text again.** Restored characters then have new ids. Two people who undo the same delete get the text twice, an offline edit inside it lands beside it, comments and authors are lost, and older undo steps need a table of moved ids.

### 3.2 Texts in rooms

Built in `packages/framework/sync` (`doc/text.rs`, `client/text.rs`, `room/text.rs`, `room/refusals.rs`, `runtime/text.rs`) and `packages/framework/sync-view/src/text_hook.rs`.

- **One id per character.** A text record takes a range of its author's sequence numbers, so gap tracking works on ranges. Typing that was not sent yet joins the last record.
- **Refusal.** The author retracts exactly the refused operation. If accepted text hangs below refused text, the room keeps the refused ids as an invisible placeholder and sends it along; it creates one only when something accepted refers to it, so a peer without write permission leaves no trace.
- **Units: all or nothing** (`SyncClient::unit`, `RoomHandle::unit`, `RoomPolicy::validate_unit`). What a user does in one go has consecutive ids and one verdict. A delta names its units next to its records (`NvCrdtDelta::units`), so nothing about a record changes and a catch-up can send joined runs of text; the receiver cuts them at the border of a unit. The room checks everything that could fail (the rule, the kind of every slot, limits, references) before it applies the first record. Every replica remembers which operations were one unit (`SyncDoc::unit_of`), so its author sends it whole again after a lost connection. An action that fails halfway is taken back and nobody hears of it. `RoomHandle::edit_text` is one unit, and so is every command of the editor.
  A unit may take 4 MiB, about 1,300 pages of plain text. It travels in one frame, which holds 16 MiB: a whole room has to fit into one for whoever joins, so parts of a unit in several frames would only allow documents nobody can open.
- **A refused list entry leaves its place** (`CrdtRecord::RgaRefused`) if an accepted one stands behind it, as refused text does.
- **One verdict.** The room judges every operation once, even when it arrives again inside a larger catch-up record. It repeats its refusals whenever the author asks for a catch-up.
- **Text typed and deleted before it was sent** never leaves the client, online or offline, unless its author undoes the delete later.
- **Nobody decides about text that does not exist yet.** The room refuses a delete of characters it has never seen, and a statement about somebody else's operation, or an answer to somebody else's statement, that it does not have. Only an author's own operations may overtake each other.
- **A peer id belongs to one local state.** It is random. Whoever starts without local state is a new peer, so no id is ever used twice and nothing has to be renumbered. The author of a text is the person behind the peer, not the peer. A join carries the last number the client used; if the room knows a later one, somebody uses a copy of an older state, and the room refuses it. The price is one entry in all version vectors per session that wrote something (measured: 16 bytes in every join and digest, so 32 KB after 2,000 such sessions; a keystroke stays at 126 bytes).
- **The room confirms what is stored** (`RoomStorage::App`, `Room::confirm_saved`). Everyone else sees an edit at once; only its author waits.
- **A room that knows less than a client** went on from an older copy. It draws a new epoch each time it is loaded, so clients compare what they know. The client takes over the state of the room and sends its own operations again, under the ids they had. What has lost its place goes to where its left neighbor is now (`client/rewind.rs`). Others may know the old place, so after a restart of the room every client takes over its whole state once. What others wrote is set aside, because the room cannot tell whether they really wrote it. Rejected: merging it into the document on the client alone, which leaves two versions that never meet; sending it as before, which lets everybody write in the name of others.
- **People.** A `PeerId` is the author of a run; the room keeps whose it is (`Room::people`, `sync/src/people.rs`) for good, as part of its saved state. The person comes from the connection, never from the client. A policy gets the principal and the people, so “may this person take back that delete” can be answered for all their devices.
- **Access changes** while connected: `Room::recheck_access` asks the policy again. Whoever is out hears `AccessRevoked` and nothing else; what they had queued stays with them.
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

- **Split** inserts one separator character. Ids, authors, comments, and undo steps behind it stay valid. Enter at the very end of a block starts a new text instead, so texts stay short. Undoing a split deletes the separator again. The text behind it stays a segment of its own, because entries may name it, and continues what stands before it, unless somebody has moved it since. A separator that a program deletes without undoing the split still separates.
- **Join** marks the second segment as a continuation of the block before it. It touches no text.
- **Move** gives a block a new slot. The old slot stays as a gap, so whatever followed the block stays where it was.
- **Remove** deletes the characters and hides the block, unless text that somebody typed there at the same time is still visible: then the block stays with it.

**Every segment is in exactly one block, or removed.** That is how the function is built, not a property of well-behaved entries: each segment has one latest word on whether it continues another one, a circle is broken by the later entry giving way, and what cannot be reached from the start of the document comes at its end.

| At the same time | Result |
| :-- | :-- |
| A joins 1+2, B joins 2+3 | one block 1+2+3 |
| A joins 2 to 1, B moves 2 behind 3 and joins it there | 2 is in one of them, the same for everybody |
| A splits 2, B joins 2 to 1 | 1 + front of 2, then the rear of 2 |
| A moves 2, B splits it | both parts move |
| A removes 2, B splits it | both parts are gone; what B typed stays |
| both split at the same place | an empty block in between: two people pressed Enter |
| A inserts a block behind 2, B splits 2 | it comes behind both parts |

**Between two parts of a joined block** (between "front" and "rear" of "frontrear"), typed text goes to the front part: typing on stays with what it continues. If the block is split there again, it stays in front. Selecting, deleting, and formatting over the seam become one edit per part and are undone as one.

**Undo** says that the entries of a step are not in effect, whatever they did. The entry before counts again by itself, and one that somebody wrote since still wins. An entry that is not in effect keeps its slot, so what others put behind it stays there, and an inserted block stays while there is text of others in it.

**The order of the log** is the order of its list. Everybody appends behind the last entry they see, so an entry comes after all its author knew, for everybody, and of two about the same thing the later one counts. There is no number an author could choose to be the last word for good.

**Identity.** A block is named by the segment it begins with. Splitting leaves the name with the front part; the rear part has a new one and knows what it was split off (`split_from`). After a join, the name of the rear part leads to the block that has its text (`Structure::block_of`), and names it again when they part. One exception: Enter at the very start of a block inserts an empty one in front, so the name stays with the text.

**Entries come from other people's programs.** `Entry::from_value` reads only what an editor could have written: characters and operations that can exist, at most 16,384 runs of them. How many characters a run claims to have costs nothing. A room policy refuses entries it cannot read.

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
- **Declining** a suggestion says that its entries are not in effect, and so does undoing it.
- **Origin** is formatting, not authorship: a program marks what it writes with a kind of its own (`Schema::with_origin`), and `Block::marked` finds the characters that are still its words. What a person types into them is not marked. The mark stays through splitting, joining, moving, undo, and accepting; a copy keeps it; clearing it means somebody has checked the text.
- **Copy and paste inside a document** (`Fragment`) keep kinds, attributes, origin, and the kinds of formatting the schema names. Comments are not copied: a comment belongs to one place.
- **Undo** reverts the local user's transactions in place, never someone else's text.
- Block kinds state what they allow. An unknown kind from a newer peer is kept and shown as locked, never dropped.

### 3.4 Statements

This replaces how § 3.3 replaces passages and decides about suggestions. Steps 1 and 2 of the order at the end are built: units, statements, undo on top of them, and the order in the log.

**The problem.** A rewrite is two things today: deletes in the old text and an entry in the log. Each has its own rule for who switched it off (`Votes` in the text, voices in the log), and both travel and are judged on their own. Whenever the two disagree, words are lost or a sentence appears that nobody wrote: two people who decide differently at the same time leave two empty versions, a refused entry leaves its deletes behind, and undoing a rewrite below another one puts the old words next to the new ones.

**The rule.** What a document says follows from the statements in effect, and from nothing else.

1. **No statement hides a character it does not name.** A statement names what its author saw. Whatever else shows up in the same place was written by somebody who did not know of it, so it stays visible or stands there as a version.
2. **A statement is in effect or not, as a whole.** Its deletes, its formatting, and its entries have one state, kept in one place.
3. **A statement says which earlier ones it answers.** Two that do not answer each other were made at the same time. No clock and no rank is involved.

#### Units: all or nothing

Built, see § 3.2. This belongs in `nativeview-sync`, not in the editor: moving a card from one list to another or a booking with its counter have the same problem.

- A policy that wants "text of this peer only with its origin" sees both together in `validate_unit`; `nativeview_editor::names_its_origin(records, kind)` answers that question.
- A single record, such as a keystroke, is its own unit and travels as it is. Typing does not join a unit.

#### Saying what is in effect

Built in `crdt/src/says.rs` and `sync/src/doc/says.rs`.

`CrdtRecord::Say { op, on, about, answers }` says whether operations are in effect. It is about any number of slots at once, texts and lists.

- `about` names operations by slot. Deletes, formatting, and list entries can be switched; `chars` limits it to some characters of a delete, for restoring part of a passage. Inserted characters are not switched: whoever wants them gone names them in a delete (rule 1).
- `answers` names the earlier statements about the same operations that this one replaces. Those that nobody has answered stand. If they agree, that is what holds. If they do not, the operation is **contested** and has no effect: a contested delete hides nothing.
- Without any statement, an operation is in effect, except in a unit marked as **proposed**.
- `CrdtRecord::Unsay { op, say, taken }` takes an own statement back, or lets it count again. One that is taken back neither stands nor answers, so exactly what held before holds again, with the names of those who said it. Only the latest one about a statement is kept, once the room has judged it.

**Why there is no third value "as if nobody had said anything".** B chose "30" and C "7 working" at the same time, so the place is contested. A decides for "30" and undoes that. With a value `Open`, A's undo answers A's decision, which has answered B and C: nobody's statement is left but `Open`, and the place shows as if B and C had never chosen. Taking A's statement back brings their disagreement back.

**Undo and redo.** The first undo of a step deletes the characters it had inserted, and says `off` about the rest, answering only own statements: what somebody else decided stands. After that, undo and redo take these statements back or let them count again.

A redo means it. If somebody else has said otherwise in the meantime and its author sees that, the redo says anew that the step is in effect and answers them. What its author does not know yet stands next to it, so a sentence stays visible that somebody restored unseen. Undoing the redo takes that statement back, and what the other one said holds again.

New text never travels in a statement. Text its author had never sent follows in `TextOp::Fill`, so a rule sees all text that is written in one place (`TextOp::added_text`).

**Who may say what.** `RoomPolicy::validate_record` gets the document with every record. `SyncDoc::statement(record)` is what a `Say` or an `Unsay` is about, and `SyncDoc::concerns_others(record, is_same_person)` whether any of it was made by somebody else. The room itself refuses a statement about somebody else's operation that it does not have, and an answer to a statement it does not have. A statement about an own operation that was refused is harmless: there is nothing to switch.

| Way | Why not |
| :-- | :-- |
| One latest word per person and operation | two people who decide differently are both right, so nothing tells a decision from the state before it |
| A clock decides | the one with the fast clock wins, and nobody notices that there were two |
| `Open` as a third value | see above |

#### Replacing a passage

One unit: a delete that names the old characters, an entry `Replace { from, to }` with the place, the insert of the new text into a text of its own, and its formatting. The entry repeats neither the characters nor the deletes: they are in the same unit.

**The place** is what is read between two characters outside, in the order of the block, whatever text it is in. It has **changed** when there is something in it that the unit does not name: a character (a separator is one), a delete or a formatting that begins or ends in it, or another rewrite. An insertion is a rewrite that names no character.

- Two rewrites are in conflict when they name a common character, or when one names none and stands in the other's place or at its edge. Two that replace neighboring words are not.
- What is typed exactly between two neighboring places belongs to the front one.
- Deleting or replacing the word next to a passage does not change it. Typing directly next to it does.
- Formatting that reaches beyond the place on both sides also covers the new text. Formatting or a comment that begins or ends in it is a change.

**One question, one function.** `TextSeq::passage` keeps edges and characters, `TextSeq::passage_state` answers `Same` or `Changed`, and the editor asks it for every text the place runs through. `EdgeChanged`, the neighbors, and the second implementation in `parts.rs` go.

**An open passage** has a version for every rewrite that nobody has turned down, and one for the old passage if it has changed. A version is turned down by a choice that names it, unless there is something in it that the choice did not know. Each version tells who wrote its characters (from their ids), who chose it, and who only wrote the rewrite.

**A choice** is a unit: an entry `Choose { place, version, seen }` and one say per rewrite, `On` for the chosen one and `Off` for the others, answering all earlier ones. It deletes nothing: the text of a version nobody chose is not read because its rewrite is off. `seen` are the operations in the place its author knew, so whatever arrives later opens it again.

**A rewrite whose ground is gone.** A rewrite made inside another one stands and falls with the place it is in. If the outer one is taken back, the inner one is a change in it that its author did not name, so the outer text stays as a version, with the inner rewrite in it. If somebody chooses against the outer one and knew the inner one, both are gone. A rewrite never becomes a block of its own.

#### Suggestions

A suggestion is a unit marked as proposed: the same records as the change itself, with no effect until somebody says `On`. One part is one unit, so a part that was refused is missing as a whole, and parts are named by the id of their unit and not by their number.

- **Accept** is one `On`. Two people who accept at once say the same thing, and one of them can take it back alone.
- **Decline** is `Off`. `On` against `Off` at the same time leaves the passage open, with both names. Today the acceptance silently wins.
- **Keep both** says `On` for the entry and `Off` for the delete, with an entry `Beside { order, joint }`. `order` puts the new text in front or behind. `joint` is a text of its own that holds a space or nothing, chosen by what the two sides end and begin with. If several people do this at once, the joint that comes first in the log is read, so there is one space.
- **What is out of date.** Every part has a state, not only rewrites: `Changed` also when the kind of the block is not the one its author saw, when the block it should follow has been removed, or when the place now runs over two blocks.
- **Taking back an acceptance** can leave words of others in the accepted text. A rewrite then is an open passage with that text and the old one. An inserted block stays where it is, as an open passage with its text on one side and nothing on the other. What was put behind it stays there, because a slot stays a slot whether its entry is in effect or not.
- **`Editor::withdraw`**, and undo by its author, say `Off` and delete the characters of the proposal in one unit. From then on the room keeps them to itself like all deleted text. If somebody has accepted it without knowing that, the acceptance and the withdrawal are contested: the text stays readable until a person decides.

#### Text of replaced passages

Replaced characters are deleted characters, so nobody who joins later gets them, and `nativeview-sync` needs to know nothing about passages. One case needs more: an open passage shows the old words next to the new ones, and a late reader has to see the same versions as everybody else.

- `SyncClient::request_text(key, spans)` asks the room for characters without text. `RoomPolicy::may_read_hidden(principal, doc, key, spans)` decides, and refuses by default.
- `nativeview_editor::is_in_open_passage(doc, key, spans)` is the answer for documents. It reads the document once per request, and requests come only from people who joined while a passage was open.

| Way | Why not |
| :-- | :-- |
| The room computes what is hidden from the log, through a hook for every catch-up | every server has to run the editor's code to send anything, a forgotten hook leaks silently, and each join reads all documents |
| A mark "do not send" next to the text, separate from what is in effect | two states again. When they disagree, text is missing or leaks |
| Keep the old words in the entry | the log goes to everybody |
| **A delete that is in effect while its unit is** (chosen) | one state for the document and for what travels. Costs the request above |

#### Order in the log

Built, see § 3.3.

#### At the same time

P1 to P24 are the cases of the review these rules come from.

| | At the same time, or in this order | Today | Then |
| :-- | :-- | :-- | :-- |
| P1 | A inserts "30", B "7 working" at one place | 307 working | {30 \| 7 working}; the second of two suggestions is `Changed` once the first is accepted |
| P2 | A: "14" → "30", B inserts "0" behind or inside "14" | 300 | {30 \| 140}, {30 \| 104} |
| P3 | A: "14" → "30". B, knowing it: "within 30 days" → "at once". A undoes | {at once \| within  days}14 | {at once \| within 14 days} |
| P4 | A accepts "30", B types " working" behind it, A undoes | B's word is in the open suggestion | {30 working \| 14}, with B among its authors |
| P4 | A accepts a block, B writes in it and adds one behind it, A undoes | the block is gone, B's own is at the end | {Clause. B's words \| } where it was, B's block behind it |
| P5 | a passage over two joined parts, then somebody parts them there | `Same`; text goes from both blocks | `Changed`. Accepted: {1+2 \| one} in the first block, " two omega" untouched |
| P6 | A and B write "30", one of them bold or as a program | one of the two formats is lost | {30 \| **30**}. Once only if words, formatting, and origin are the same |
| P7 | A chooses "30", B "7 working" | { \| \| 14} | {30 (A) \| 7 working (B)}, open until somebody who knows both chooses |
| P7 | A chooses "30", B the typed "140" | { \| 14} | {30 (A) \| 140 (B)} |
| P7 | both choose the same | it | it |
| P7 | A accepts, B declines | accepted | {30 (A) \| 14 (B)} |
| P7 | A accepts instead of, B next to the passage | " 30" | {30 (A) \| 14 30 (B)} |
| P7 | both accept next to it | 14  30 | 14 30 |
| P8 | B rewrites "long" in A's new text, A undoes A's | B's word is a locked block at the end | {30 working days \| 14 days} |
| P9 | A: "14" → "30", B: " days" → " weeks", C types "0" between them | the "0" is in two passages | {30 \| 140} weeks |
| P10 | a suggestion with a part that inserts nothing | the next part changes its meaning | refused before anything is written |
| P11 | pasting blocks next to an open passage | an error, and an empty block | an error, and nothing else: a failed command never sends its unit |
| P12 | a rule refuses the text, the entry, or the origin of a rewrite | the old words are gone, or a program's words look like a person's | the document is as before, for everybody |
| P13 | an entry that claims to be the last word for good | no effect, by a limit | cannot be written |
| P14 | an entry about billions of characters | read at once | read at once |
| P15 | somebody marks a program's words with the program's mark | they are no longer the program's | a mark of an origin kind on foreign characters has no effect; clearing it does |
| P16 | the author takes a suggestion back | everybody who joins reads it | nobody new gets it |
| P17 | keep "14" and "(30)", "–30", "„30“" | 14(30) | 14 (30), 14 –30, 14 „30“ |
| P18 | a kind is suggested, then somebody changes it. A block is to follow one that is removed | `Same` | `Changed`. Accepting still works: it is a decision of the one who sees it |
| P19 | a rewrite of an empty block | in the block | the same |
| P20 | P7 for two accepted suggestions | {30 \| 7 working \| 14} | {30 (A) \| 7 working (B)} |
| P21 | one accepts a rewrite of a word, the other the removal of the block | open, both versions | the same: { \| Fee: 200 EUR} |
| P22 | an entry behind one that was refused | works through its rank | works through a placeholder |
| P23 | a split is refused, text typed behind it is not | the text is there, the split is not | the same |
| P24 | A: "two" → "2", B splits inside "two" | {2 \| tw¶o} | the same. Choosing one gives exactly what it showed |
| | A deletes a sentence and undoes that, B restores it at the same time, A redoes | A knew of B's: deleted. A did not: it stays visible | the same |
| | and A undoes the redo | the sentence is visible | the same: what B said holds again |
| | A types a word and undoes that, B restores it, A redoes and undoes again | the word is gone | it stays: A's undo does not decide about what B said |
| | A comments on "14" or makes it bold, B: "14" → "30" | comment and bold are gone | {**14** \| 30} |
| | A makes the whole paragraph bold, B: "14" → "30" | "30" is not bold | all bold |

#### What goes

Gone with step 2: `TextOp::TakeBack` and its votes; `Change::Withdraw`, `Decline`, `Reopen`, `Return`, `Show`; `Entry::rank`; the restoring entries of undo.

Still to go: `Change::Accept`; `Replace::deletes` and the characters in `Stretch`; `Entry::suggested`; `Replacement`, `voices`, `known`, `drop_replacement`, `deletes_on_passage`; `PassageState::EdgeChanged`; `Passage::block`, which nobody reads. Older documents cannot be read.

#### What changes for a surface

| Now | Then |
| :-- | :-- |
| `Block::{id, kind, attributes, segments, split_from, open}`, offsets, `text`, `marked` | the same |
| `OpenPassage { id, at, versions }` | the same, and `at` as before |
| `Version::{replacement, author(), text(doc), chars()}` | `Version::{id, authors(), chosen_by(), text(doc), chars()}`. `id: Option<Id>`, `None` is the old passage |
| `Editor::choose(passage, index)` | `choose(passage, version: Option<Id>)`: an index can mean another version by the time somebody clicks |
| `SuggestedPart` by index, `accept(id, parts, keep)` | `SuggestedPart::id`, `accept(&[part ids], keep)`, `Keep::{New, Before, After}` |
| `SuggestionStatus::{Open, Accepted, Declined}` | and `Contested`, `Withdrawn` |
| `SuggestedPart::passage` | `state`, for every kind of part |
| `Editor::undo`, `redo` | the same |
| | `Editor::withdraw`, `Editor::missing_text(doc)` with what to pass to `request_text` |

#### What it costs

Measured today, optimized, on a desktop that was busy with other work, so the times are upper bounds and a comparison and not a promise:

| Document | Reading it | One keystroke |
| :-- | --: | --: |
| 300 blocks | 1.1 ms | 0.9 ms |
| 300 blocks, 100 rewrites | 1.4 ms | 3.2 ms |
| 2,000 blocks | 22 ms | 38 ms |
| 2,000 blocks, 500 rewrites | 22 ms | 22 ms |

A keystroke costs a whole read, and seven times the blocks cost twenty times as much: `Structure::fill` looks through every latest entry for the attributes of each block. Rewrites do not add much.

**Keystroke.** Typing stays a plain text operation: no unit, no entry, no say. Every command reads the whole structure today. The editor keeps the structure it has read, with the revision of the log and of each text. While the log is the same, a change in a text moves only the ranges of the segments of that text, and the places that run through it are asked again. That is O(segments of the text), a handful, whatever the length of the document.

**Reading.** The effect of an operation is looked up and not computed from all entries. Finding the conflicts takes one walk over what is read, with the places that are open at that point, so O(entries + segments + rewrites · log rewrites) and no comparison of every rewrite with every segment.

**Traffic.** Accepting is one say of about 30 bytes instead of one delete per text and an entry that names them all. The rewrite names its characters once instead of twice.

**Goal, checked by a benchmark and an allocation test:** 2,000 blocks with 500 rewrites read in under 5 ms, and one keystroke in them under 50 µs, optimized on a desktop.

#### Order of building

Each step lands alone, green, with the table above as tests that are red first.

1. (Built, § 3.2.) `Unit` and `validate_unit` in `nativeview-crdt` and `nativeview-sync`, placeholders for refused list entries. The editor sends its transactions as units. This closes P12.
2. (Built.) `Say` in both crates, `History` on top of it, `TakeBack` goes. The editor's undo becomes `Say`, `rank` goes.
3. One `passage_state`, places, conflicts, `Choose`, versions with authors and choices. This closes P1 to P9, P20, P21.
4. Proposed units, `withdraw`, `Beside`, states for every part. This closes P16 to P18.
5. `request_text`, the cached structure, and attributes looked up by block.

## 4. Editing surface

### 4.1 Between blocks

Enter splits, Backspace at the start joins, arrows and Home/End cross blocks at the same horizontal position, Tab indents lists. During IME composition no structural command runs and remote edits to that block wait.

### 4.2 Peer carets and highlights

`TextInput` gains one resource listing decorations: a caret or range, color, and label. Every leaf paints it over its own text geometry. App highlights such as a comment or a source link are spans with a key, and pointer events report that key.

### 4.3 Selection across blocks

**`TextRegion`** is a table on the container of the blocks (in `nativeview-text-input`, next to `TextInput`). It says: the text fields inside are read as one text. An editor with one field needs none.

| | Without a region | In a region |
| :-- | :-- | :-- |
| Who takes input on Web | the field (`contenteditable`) | the container; the fields are plain elements in it |
| Who takes input on Skia | the field with the focus | the container; it knows which field has the caret |
| Selection | inside one field | from a place in one field to a place in another |

Two events, on the container:

- **`SelectionChange`**: anchor and focus, each a field and a byte offset. A caret is both at the same place.
- **`Command`**: something the fields cannot do alone, with the range it is about and its text: insert, break, delete, paste, undo, redo, copy, cut. The app answers with a transaction of the editor and a new selection.

**Who does what.** Typing and deleting inside one field stays a `Change` of that field, as without a region; most keys never reach the app as a command. A command is sent when the range spans fields, when Enter splits, when Backspace or Delete stands at the edge of a field, and always for undo, redo, and paste, because the document has one history and a paste may bring several blocks. Moving never reaches the app: on Web the browser moves the caret through the region, on Skia the region keeps the horizontal place across fields as `FieldText` does across lines.

**An input method over several fields.** The browser would merge the elements. At `compositionstart` the region therefore collapses the selection to its start and sends the deletion as a command; the composition goes on in the first field.

**When a command is about nothing**, it is still sent: Backspace at the very start of a field without one before it has an empty range, and an app may turn a list item into a paragraph. Shift+Enter stays in the field as a line break.

**Clipboard.** On copy and cut the region writes the plain text of the range at once, inside the browser's event, and sends the command; an app that has more to give writes HTML and Markdown with the clipboard module while the user's action still allows it. A paste command carries both forms, plain text and HTML.

**What is no text**: bullets, numbers, buttons, and comments between the fields are not editable (`contenteditable="false"`), so the caret passes over them. A place the browser reports in one of them counts as the nearest place in a field.

**Built** on Web (`nativeview-text-input-web`, `src/rich/region.rs`) and on Skia (`nativeview-text-input`, `src/editing/region/`). On both the region has the focus and one field the caret, so an app is written once. Two things browsers taught us:

- What is no text is not selectable either (`user-select: none`). Where a region begins or ends with something that is only not editable, Chrome and Safari answer "select all" with a caret.
- "Cancelable" is not a promise. Chrome on Android deletes after the event was canceled. Until the end of the task, every change that comes from no commit is undone in reverse.

**All blocks stay in the page**, without `content-visibility`. Measured with 2,000 blocks on the real model in Chrome 159: scrolling keeps 60 frames a second and needs 3 ms of each. With `content-visibility: auto` it needs 6 ms, the length of the page is a guess (69,000 instead of 112,000 px), and Firefox drops to 33 ms and more between two frames. Layout is 1 to 2 ms of a key. What a key costs is reading the document (§ 3.4, Keystroke).

Touch uses the browser's own handles on Web and block handles elsewhere (slice 7).

### 4.4 Clipboard

Copy writes HTML, Markdown, and plain text. Paste maps known HTML to registered kinds, strips the rest, and never runs markup. Hidden text in pasted content is dropped and reported. **Built**: `HtmlRules` in `packages/framework/editor` reads HTML and writes HTML, Markdown, and plain text. The surface puts them on the clipboard with `nativeview-clipboard`, which holds HTML and one text; the app decides whether that text is Markdown.

What a document cannot show stays as text and never changes its meaning: the rows of a table are lines with tabs, footnotes follow at the end, a number that counting does not give ("a)", "1.2", "3.") is an attribute of its item or stands in its text, "10²" does not become "102", and pictures are counted and leave their description. The reader was held against 101 recorded clipboards of Word and Google Docs: no word is lost.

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
| 4b | Statements (§ 3.4) | the table in § 3.4 as tests, and a random test in which refusals, lost frames, and undo lose no word of anybody |
| 5 | `BlockEditor` on Web and Skia: structure keys, toolbar, clipboard | live check including IME (Japanese, German dead keys), VoiceOver, 300 blocks |
| 6 | Peer carets and decorations on every leaf | live check on each locally runnable host |
| 7 | Cross-block selection, touch handles | live check with mouse, keyboard, and touch |
| 8 | Slash menu, mentions, tables, images, Markdown round trip | backlog entry closed |

## 7. Rejected

- **`contenteditable` as the document on Web**, with the DOM as the source of truth: the browser would decide what the document is. § 2.1 uses the attribute only for input and selection.
- **`EditContext` on Web:** it separates input from the DOM, which is what § 2.1 has to arrange by hand, but only Chromium has it (December 2026).
- **Markdown as the stored format:** loses author, anchors, and block identity. It stays an import and export format.
- **Operational transformation:** needs a central order for every keystroke and does not work offline.
