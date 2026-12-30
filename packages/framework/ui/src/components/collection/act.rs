//! What keys and the clipboard do, in every layout: [`keys`], [`commands`] and [`act`].

use std::rc::Rc;

use nativeview_abi::{InteractionEvent, ValidatedEvent, is_close_request_key};
use nativeview_clipboard::DirectClipboardClient;
use nativeview_collection_view::prelude::{Block, Command, Key, Outcome};
use nativeview_primitives::data_table::{FormulaGuard, encode_delimited_cells, parse_delimited_cells};
use nativeview_reactive::{Memo, untrack};
use nativeview_tables::tables::Interaction;
use nativeview_view::{EventCx, Modifier, TypedEventModifier};

use super::{CollectionFrame, cell};
use crate::components::control_chrome::use_is_rtl;
use crate::shortcuts::use_is_apple_platform;

/// Whether a key gives up what people are doing here: Escape, or Back on a phone.
///
/// That is an edit in a cell, or something that is dragged. Neither is an overlay that the runtime closes, and the focus
/// stays in the collection.
pub(crate) fn gives_up(key: &str) -> bool {
    is_close_request_key(key)
}

/// Does what the keys mean while the node has the focus, and takes what is pasted there.
///
/// Keys without a meaning go on to whoever is around the collection, as Tab at the end of it. An open editor has its
/// own keys, and so has what makes the collection `is_busy`, as a menu or a drag. If an editor has no focus, Escape and
/// Tab still end the edit.
pub(crate) fn keys(frame: CollectionFrame, is_busy: impl Fn() -> bool + Copy + 'static) -> impl Modifier {
    let paste = paste(frame, is_busy, move |text| frame.table.paste(cells_of(text)));
    (commands(frame, is_busy, move |command| frame.table.run(command)), paste)
}

/// Hands what is pasted to `put`, while the node has the focus, no editor is open, and nothing else `is_busy`.
pub(crate) fn paste(
    frame: CollectionFrame,
    is_busy: impl Fn() -> bool + 'static,
    put: impl Fn(&str) + 'static,
) -> impl Modifier {
    TypedEventModifier::<Interaction> {
        event: InteractionEvent::Paste,
        listener: Rc::new(move |cx| {
            if is_busy() || is_for_an_editor(frame, cx) {
                return;
            }
            let text = cx.paste_payload().and_then(|payload| payload.text().map(str::to_owned));
            if let Some(text) = text.filter(|text| !text.is_empty()) {
                cx.prevent_default();
                cx.stop_propagation();
                put(&text);
            }
        }),
    }
}

/// The cells that a text from the clipboard stands for.
pub(crate) fn cells_of(text: &str) -> Vec<Vec<String>> {
    parse_delimited_cells(text, b'\t')
}

/// Hands what the keys mean to `run`, while the node has the focus, no editor is open, and nothing else `is_busy`.
///
/// `run` never gets [`Command::Paste`]: the host sends the text in an event of its own, unless the key is taken.
pub(crate) fn commands(
    frame: CollectionFrame,
    is_busy: impl Fn() -> bool + 'static,
    run: impl Fn(Command<'_>) -> Outcome + 'static,
) -> impl Modifier {
    let is_apple = Memo::new(use_is_apple_platform);
    let is_rtl = Memo::new(|| use_is_rtl(None));
    TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.is_composing() || is_busy() || ev.in_text_input() {
                return;
            }
            if let Some(edit) = untrack(|| frame.table.editing()) {
                // An editor keeps its keys. This one of an app did not take the focus, and people still have to get out.
                let cell = frame.field(&edit.field).map(|field| frame.context(&edit.record, &field));
                if cell.is_some_and(|cell| cell::ends(frame, &cell, ev)) {
                    cx.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            let (primary, other) = if untrack(|| is_apple.get()) {
                (ev.meta(), ev.alt() || ev.ctrl())
            } else {
                (ev.ctrl(), ev.alt() || ev.meta())
            };
            let name = if ev.key() == "Space" { " " } else { ev.key() };
            let key = Key { name, shift: ev.shift(), primary, other };
            let page = frame.page.with(|page| *page);
            let command = key.command(page, untrack(|| is_rtl.get())).filter(|command| *command != Command::Paste);
            let outcome = command.map_or(Outcome::Ignored, &run);
            if outcome != Outcome::Ignored {
                cx.prevent_default();
                cx.stop_propagation();
                act(frame, outcome);
            }
        }),
    }
}

fn is_for_an_editor(frame: CollectionFrame, cx: &EventCx<'_, ValidatedEvent<'_>>) -> bool {
    cx.event().in_text_input() || untrack(|| frame.table.editing()).is_some()
}

/// Does what is left to do after a key or a click.
pub(crate) fn act(frame: CollectionFrame, outcome: Outcome) {
    match outcome {
        Outcome::Copied(block) => copy(frame, &block),
        Outcome::Open(record) => {
            frame.open(&record);
        }
        Outcome::Ignored | Outcome::Done | Outcome::Paste => {}
    }
}

fn copy(frame: CollectionFrame, block: &Block) {
    let (rows, columns) = block.size();
    // People paste this into a table, not into a file, so a cell that looks like a formula stays as it is.
    let text = encode_delimited_cells(rows, columns, '\t', FormulaGuard::None, |row, column| {
        block.text(row, column).to_owned()
    });
    // Without a clipboard, the cells can still be pasted in this table.
    frame.with_host(|host| {
        if let Some(clipboard) = host.client::<DirectClipboardClient>() {
            let _is_written = clipboard.write_text(&text);
        }
    });
}
