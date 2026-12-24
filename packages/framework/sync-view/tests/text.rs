#![cfg(not(target_arch = "wasm32"))]
//! [`use_synced_text`]: an editor follows remote typing without replacing its text.

mod common;

use core::cell::{Cell, RefCell};
use std::rc::Rc;

use common::{deliver_hub_to_rooms, pump_surface};
use nativeview_abi::SurfaceId;
use nativeview_reactive::create_effect;
use nativeview_sync::text::{AnchorBias, MarkExpand, MarkKind, TextChange};
use nativeview_sync::{
    CrdtRecord, CrdtValue, MemorySyncHub, PeerPrincipal, RoomConfig, RoomPolicy, SessionId, Shared,
    SyncClient,
};
use nativeview_sync_view::prelude::*;
use nativeview_view::{ReactiveSurface, Text};

const ROOM: RoomId = RoomId::of("test.view.text");
const BODY: SyncTextKey = SyncTextKey::of("doc.body");
const NOTES: SyncTextKey = SyncTextKey::of("doc.notes");
const BOLD: MarkKind = MarkKind::new(1, MarkExpand::After);

/// Refuses text with a `#`.
struct NoHash;

impl RoomPolicy for NoHash {
    fn validate_record(
        &self,
        _principal: &PeerPrincipal,
        record: &CrdtRecord,
        _people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if format!("{record:?}").contains('#') {
            return Err((SyncRejectReason::ConflictRejected, "no hash"));
        }
        Ok(())
    }
}

/// What a native text field would hold: its own copy of the text and a caret.
#[derive(Default)]
struct Field {
    text: String,
    caret: usize,
    spliced: usize,
    resets: usize,
}

struct Desk {
    hub: MemorySyncHub<NoHash>,
    rooms: Vec<(SessionId, RoomHandle)>,
    now: u64,
}

impl Desk {
    fn new(peers: u64) -> Self {
        let mut hub = MemorySyncHub::with_policy(RoomConfig::new(ROOM), NoHash, 1);
        let mut rooms = Vec::new();
        for peer in 1..=peers {
            let sid = hub.add_client(SyncClient::new(ROOM, PeerId::new(peer)));
            let clock = Shared::new(ManualSyncClock::new(1_000));
            let room = RoomHandle::local_client_with_clock(ROOM, PeerId::new(peer), clock);
            room.with_client_mut(|c| c.connect());
            rooms.push((sid, room));
        }
        let mut desk = Self {
            hub,
            rooms,
            now: 1_000,
        };
        desk.exchange();
        desk
    }

    fn exchange(&mut self) {
        self.now += 50;
        let peers: Vec<_> = self.rooms.iter().map(|(sid, room)| (*sid, room)).collect();
        deliver_hub_to_rooms(&mut self.hub, &peers, self.now);
    }

    fn room(&self, ix: usize) -> RoomHandle {
        self.rooms[ix].1.clone()
    }

    fn text(&self, ix: usize) -> String {
        self.rooms[ix].1.with_doc(|d| {
            d.read_text(BODY.state_key())
                .map_or_else(String::new, |t| t.as_str().to_owned())
        })
    }
}

/// A mounted component that mirrors the text into a [`Field`] through `changes`.
struct Mounted {
    surface: ReactiveSurface,
    text: UseSyncedText,
    field: Rc<RefCell<Field>>,
    frame: u64,
}

impl Mounted {
    /// Uses the handle the way an event handler of the component would.
    fn act<R>(&self, f: impl FnOnce(UseSyncedText) -> R) -> R {
        self.surface.run_in_runtime(|| f(self.text))
    }

    fn insert(&self, at: usize, text: &str) {
        self.act(|t| t.insert(at, text)).expect("insert");
    }

    fn value(&self) -> String {
        self.act(|t| t.get().to_string())
    }

    fn pump(&mut self) {
        pump_surface(&mut self.surface, &mut self.frame);
    }
}

fn mount(room: RoomHandle) -> Mounted {
    let handle = Rc::new(Cell::new(None));
    let field = Rc::new(RefCell::new(Field::default()));
    let (slot, mirror) = (Rc::clone(&handle), Rc::clone(&field));
    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let (slot, mirror) = (Rc::clone(&slot), Rc::clone(&mirror));
        RoomProvider::new(room.clone(), move || {
            let text = use_synced_text(BODY);
            slot.set(Some(text));
            mirror.borrow_mut().text = text.get().to_string();
            create_effect(move || {
                let mut changes = Vec::new();
                let update = text.changes(&mut changes);
                let mut field = mirror.borrow_mut();
                match update {
                    TextUpdate::Unchanged => {}
                    TextUpdate::Reset => {
                        field.text = text.get().to_string();
                        field.resets += 1;
                    }
                    TextUpdate::Changed => {
                        let now = text.get();
                        // One splice at a time is what a native field can take; its bytes are
                        // read from the current text, which has them when it was the last change.
                        for change in &changes {
                            field.caret = change.change.map_offset(field.caret, AnchorBias::Left);
                            if let (
                                TextChange::Splice {
                                    at,
                                    removed,
                                    inserted,
                                },
                                1,
                            ) = (change.change, changes.len())
                            {
                                let new = &now[at..at + inserted];
                                field.text.replace_range(at..at + removed, new);
                                field.spliced += 1;
                            }
                        }
                        if changes.len() > 1 {
                            field.text = now.to_string();
                        }
                    }
                }
            });
            Text("")
        })
    });
    let mut frame = 0;
    pump_surface(&mut surface, &mut frame);
    let text = handle.get().expect("mounted");
    Mounted {
        surface,
        text,
        field,
        frame,
    }
}

#[test]
fn remote_typing_moves_the_caret_and_replaces_nothing_else() {
    let mut desk = Desk::new(2);
    let mut editor = mount(desk.room(0));
    editor.insert(0, "one three");
    editor.pump();
    assert_eq!(editor.field.borrow().text, "one three");
    editor.field.borrow_mut().caret = 9;

    desk.exchange();
    desk.room(1)
        .edit_text(BODY, false, |e| e.insert(4, "two "))
        .expect("edit");
    desk.exchange();
    editor.pump();
    let field = editor.field.borrow();
    assert_eq!(field.text, "one two three");
    assert_eq!(field.caret, 13);
    assert_eq!((field.spliced, field.resets), (2, 0));
}

#[test]
fn a_refused_edit_disappears_from_the_editor() {
    let mut desk = Desk::new(2);
    let mut editor = mount(desk.room(0));
    editor.insert(0, "fine");
    desk.exchange();
    editor.insert(4, " #bad");
    assert!(editor.act(|t| t.is_pending_ack()));
    editor.pump();
    assert_eq!(editor.field.borrow().text, "fine #bad");
    desk.exchange();
    editor.pump();
    assert_eq!(editor.field.borrow().text, "fine");
    assert_eq!(editor.field.borrow().resets, 0);
    assert_eq!(
        editor.act(|t| t.last_rejected()),
        Some(SyncRejectReason::ConflictRejected)
    );
    assert!(!editor.act(|t| t.is_pending_ack()));
}

#[test]
fn undo_covers_all_texts_of_the_room_in_order() {
    let mut desk = Desk::new(2);
    let editor = mount(desk.room(0));
    let room = desk.room(0);
    editor.insert(0, "body");
    room.edit_text(NOTES, false, |e| e.insert(0, "notes"))
        .expect("edit");
    editor
        .act(|t| {
            t.edit(false, |e| {
                e.replace(0..4, "new body")?;
                e.mark(0..3, BOLD, Some(CrdtValue::Bool(true)))
            })
        })
        .expect("edit");
    // Typing on joins the step before it.
    editor
        .act(|t| {
            t.edit(true, |e| {
                let end = e.as_str().len();
                e.insert(end, "!")
            })
        })
        .expect("edit");
    assert_eq!(editor.value(), "new body!");
    assert_eq!(editor.act(|t| t.marks()).len(), 1);

    assert_eq!(room.undo_text(), Ok(true));
    assert_eq!(editor.value(), "body");
    assert_eq!(editor.act(|t| t.marks()), []);
    assert_eq!(room.undo_text(), Ok(true));
    let notes = room.with_doc(|d| d.read_text(NOTES.state_key()).map(|t| t.len()));
    assert_eq!(notes, Some(0));
    assert_eq!(room.redo_text(), Ok(true));
    assert_eq!(room.redo_text(), Ok(true));
    assert_eq!(room.text_history_state(), (true, false));
    desk.exchange();
    assert_eq!(desk.text(1), "new body!");
}

#[test]
fn selections_of_peers_follow_the_text() {
    let mut desk = Desk::new(2);
    let (a, b) = (desk.room(0), desk.room(1));
    a.edit_text(BODY, false, |e| e.insert(0, "alpha beta gamma"))
        .expect("edit");
    desk.exchange();
    let selection = b.text_selection(BODY, 6, 10).expect("selection");
    b.register_local_presence(&selection).expect("presence");
    desk.exchange();

    // Typed before, directly at both edges, and inside.
    a.edit_text(BODY, false, |e| {
        e.insert(10, "|")?;
        e.insert(8, "--")?;
        e.insert(6, "|")?;
        e.insert(0, "> ")
    })
    .expect("edit");
    let seen = a.peers_meta::<SyncedSelection>();
    let theirs = seen
        .iter()
        .find(|m| m.peer_id == PeerId::new(2))
        .expect("peer");
    let (anchor, head) = a
        .resolve_text_selection(&theirs.meta.expect("decoded"))
        .expect("resolved");
    let text = desk.text(0);
    assert_eq!(&text[anchor..head], "be--ta");

    // Backwards, and a caret that stays behind the character before it.
    let back = b.text_selection(BODY, 10, 6).expect("selection");
    assert_eq!(b.resolve_text_selection(&back), Some((10, 6)));
    let caret = b.text_selection(BODY, 5, 5).expect("selection");
    desk.exchange();
    assert_eq!(b.resolve_text_selection(&caret), Some((7, 7)));

    // The selected text was deleted: the selection collapses where it was.
    let selection = b.text_selection(BODY, 9, 15).expect("selection");
    a.edit_text(BODY, false, |e| e.delete(3..text.len()))
        .expect("edit");
    desk.exchange();
    assert_eq!(b.resolve_text_selection(&selection), Some((3, 3)));
}

#[test]
fn a_handle_can_move_to_another_text() {
    let desk = Desk::new(1);
    let room = desk.room(0);
    room.edit_text(NOTES, false, |e| e.insert(0, "notes"))
        .expect("edit");
    let editor = mount(room);
    editor.insert(0, "body");
    editor.act(|t| t.rebind(NOTES));
    assert_eq!(editor.value(), "notes");
    let mut changes = Vec::new();
    assert_eq!(
        editor.act(|t| t.changes(&mut changes)),
        TextUpdate::Unchanged
    );
    editor.insert(5, "!");
    assert_eq!(editor.act(|t| t.changes(&mut changes)), TextUpdate::Changed);
    assert_eq!(changes.len(), 1);
    assert!(changes[0].local);
}

/// A peer that starts again without its state: undo follows by itself, own anchors through the shift.
#[test]
fn anchors_an_app_keeps_can_follow_a_renumbering() {
    let mut desk = Desk::new(2);
    let old = desk.room(0);
    old.edit_text(BODY, false, |e| e.insert(0, "old text"))
        .expect("edit");
    desk.exchange();
    let (sid, _) = desk.rooms[0];
    desk.hub.room_mut().on_peer_disconnected(sid, desk.now);

    let clock = Shared::new(ManualSyncClock::new(2_000));
    let room = RoomHandle::local_client_with_clock(ROOM, PeerId::new(1), clock);
    room.edit_text(BODY, false, |e| e.insert(0, "new "))
        .expect("edit");
    let mut comment = room.text_anchor(BODY, 3, AnchorBias::Left).expect("anchor");
    room.with_client_mut(|c| c.connect());
    let sid = desk.hub.add_client(SyncClient::new(ROOM, PeerId::new(1)));
    desk.rooms[0] = (sid, room.clone());
    desk.exchange();
    desk.exchange();

    let shift = room.take_renumbered().expect("renumbered");
    assert!(room.take_renumbered().is_none());
    shift.id(&mut comment.id);
    let place = room.resolve_text_anchor(BODY, &comment).expect("place");
    let text = desk.text(1);
    assert!(text[..place.offset].ends_with("new"), "{text:?} at {place:?}");
    assert_eq!(room.undo_text(), Ok(true));
    desk.exchange();
    assert_eq!(desk.text(1), "old text");
}
