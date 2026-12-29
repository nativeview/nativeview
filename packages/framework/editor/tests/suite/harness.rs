//! Several people with editors at one document, through an in-memory room.

use nativeview_crdt::OpId;
use nativeview_crdt::text::{MarkExpand, MarkKind};
use nativeview_editor::{
    Block, BlockContent, Editor, EditorError, Position, Schema, SegmentId, Structure,
};
use nativeview_sync::{
    AllowAllPolicy, MemorySyncHub, PeerId, RoomConfig, RoomId, RoomPolicy, SessionId, StateKey,
    SyncClient,
};

pub const ROOM: RoomId = RoomId::of("editor");
pub const DOC: StateKey = StateKey::of("doc");
pub const TEXT: &str = "paragraph";
pub const BOLD: MarkKind = MarkKind::new(1, MarkExpand::After);
/// Written by a program, and nobody has checked it yet.
pub const DRAFT: MarkKind = MarkKind::new(2, MarkExpand::None);
/// Not in the schema: it belongs to one place.
pub const COMMENT: MarkKind = MarkKind::new(3, MarkExpand::None);

pub fn schema() -> Schema {
    Schema::new()
        .with(TEXT, BlockContent::Text)
        .with("heading", BlockContent::Text)
        .with("image", BlockContent::Atom)
        .with_mark(BOLD)
        .with_origin(DRAFT)
}

pub struct Person {
    pub sid: SessionId,
    pub editor: Editor,
}

pub struct Desk<P: RoomPolicy = AllowAllPolicy> {
    pub hub: MemorySyncHub<P>,
    pub people: Vec<Person>,
    pub now: u64,
}

impl Desk {
    pub fn new(people: u64, seed: u64) -> Self {
        Self::with_policy(people, seed, AllowAllPolicy)
    }

    /// A document with these blocks, known to all.
    pub fn with(people: u64, texts: &[&str]) -> Self {
        let mut desk = Self::new(people, 1);
        let mut after = None;
        for text in texts {
            let id = desk.act(0, |e, c, now| e.insert_block(c, now, after, TEXT, text));
            after = Some(id);
        }
        desk.sync();
        desk.check();
        desk
    }
}

impl<P: RoomPolicy> Desk<P> {
    pub fn with_policy(people: u64, seed: u64, policy: P) -> Self {
        let mut desk = Self {
            hub: MemorySyncHub::with_policy(RoomConfig::new(ROOM), policy, seed),
            people: Vec::new(),
            now: 1_000,
        };
        for peer in 1..=people {
            let sid = desk
                .hub
                .add_client(SyncClient::with_peer_id(ROOM, PeerId::new(peer)));
            let editor = Editor::new(DOC, schema());
            desk.people.push(Person { sid, editor });
        }
        desk.sync();
        desk
    }

    pub fn sync(&mut self) {
        self.now += 1;
        self.hub.pump_until_idle(self.now, 30).expect("pump");
    }

    pub fn client(&self, who: usize) -> &SyncClient {
        self.hub.client(self.people[who].sid).expect("client")
    }

    /// Lets `who` use their editor.
    pub fn act<R>(
        &mut self,
        who: usize,
        f: impl FnOnce(&mut Editor, &mut SyncClient, u64) -> Result<R, EditorError>,
    ) -> R {
        self.try_act(who, f).expect("command")
    }

    pub fn try_act<R>(
        &mut self,
        who: usize,
        f: impl FnOnce(&mut Editor, &mut SyncClient, u64) -> Result<R, EditorError>,
    ) -> Result<R, EditorError> {
        self.now += 1;
        let person = &mut self.people[who];
        let client = self.hub.client_mut(person.sid).expect("client");
        f(&mut person.editor, client, self.now)
    }

    pub fn structure(&self, who: usize) -> Structure {
        self.people[who].editor.structure(self.client(who).doc())
    }

    pub fn blocks(&self, who: usize) -> Vec<Block> {
        self.structure(who).blocks
    }

    pub fn texts(&self, who: usize) -> Vec<String> {
        let doc = self.client(who).doc();
        self.blocks(who).iter().map(|b| b.text(doc)).collect()
    }

    /// The block whose text contains `text`, and where.
    pub fn find(&self, who: usize, text: &str) -> Position {
        let doc = self.client(who).doc();
        let found = self
            .blocks(who)
            .into_iter()
            .find_map(|b| Some(Position::new(b.id, b.text(doc).find(text)?)));
        assert!(found.is_some(), "no {text:?} in {:?}", self.texts(who));
        found.expect("found")
    }

    /// The place behind `text`.
    pub fn behind(&self, who: usize, text: &str) -> Position {
        let at = self.find(who, text);
        Position::new(at.block, at.offset + text.len())
    }

    pub fn id(&self, who: usize, text: &str) -> SegmentId {
        self.find(who, text).block
    }

    /// Somebody joins now, with nothing but what the room tells.
    pub fn join_late(&mut self) {
        let peer = PeerId::new(100 + self.people.len() as u64);
        let sid = self.hub.add_client(SyncClient::with_peer_id(ROOM, peer));
        let editor = Editor::new(DOC, schema());
        self.people.push(Person { sid, editor });
        self.sync();
    }

    /// Everybody sees the same blocks, every segment is in one place, and cached incremental
    /// structures match cold `Structure::read`.
    pub fn check(&self) {
        let first = self.structure(0);
        for who in 0..self.people.len() {
            let structure = self.structure(who);
            let cold = Structure::read(self.client(who).doc(), DOC);
            assert_eq!(structure.blocks, cold.blocks, "peer {who} cache vs cold blocks");
            assert_eq!(structure.removed, cold.removed, "peer {who} cache vs cold removed");
            assert_eq!(structure.replaced, cold.replaced, "peer {who} cache vs cold replaced");
            assert_eq!(
                structure.suggestions, cold.suggestions,
                "peer {who} cache vs cold suggestions"
            );
            assert_eq!(structure.blocks, first.blocks);
            assert_eq!(structure.removed, first.removed);
            assert_eq!(structure.replaced, first.replaced);
            assert_eq!(structure.suggestions, first.suggestions);
            check_partition(self.client(who), &structure);
        }
        for who in 0..self.people.len() {
            assert_eq!(self.texts(who), self.texts(0));
        }
    }
}

/// Every segment of every text is in exactly one block or removed, and all visible text is shown.
pub fn check_partition(client: &SyncClient, structure: &Structure) {
    let shown = structure.blocks.iter().flat_map(|b| &b.segments);
    let mut seen: Vec<SegmentId> = shown.clone().map(|s| s.id).collect();
    seen.extend(&structure.removed);
    seen.extend(&structure.replaced);
    let count = seen.len();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), count, "a segment is in two places");
    let mut texts: Vec<u64> = seen.iter().map(|s| s.text).collect();
    texts.dedup();
    let mut expected = 0;
    let mut visible = 0;
    for &text in &texts {
        let seq = client.doc().read_text(StateKey(text));
        let mut separators =
            seq.map_or_else(Vec::new, |t| t.occurrences(nativeview_editor::SEPARATOR));
        let named = seen.iter().filter(|s| s.text == text);
        let named = named.filter_map(|s| seq?.occurrence(s.separator?.into()));
        separators.extend(named.filter(|o| o.bytes.is_empty()));
        let cuts = seen.iter().filter(|s| s.text == text && s.cut > 0).count();
        expected += 1 + separators.len() + cuts;
        let standing: usize = separators.iter().map(|o| o.bytes.len()).sum();
        visible += seq.map_or(0, |t| t.len()) - standing;
    }
    assert_eq!(count, expected, "a segment is missing");
    let shown: usize = shown.map(|s| s.range.len()).sum();
    // The versions of an open passage are text as well, but not text of the block.
    assert!(
        shown == visible
            || !structure.replaced.is_empty()
            || structure.blocks.iter().any(|b| !b.open.is_empty()),
        "hidden text"
    );
    assert!(shown <= visible);
    for block in &structure.blocks {
        let decided = block.open.iter().find(|open| open.versions.len() < 2);
        assert_eq!(decided, None, "there is nothing to decide");
        let at = structure.block_of(block.id).expect("found");
        assert_eq!(structure.blocks[at].id, block.id);
    }
}

/// Who typed a visible character, by id, over all blocks.
pub fn characters(client: &SyncClient, structure: &Structure) -> Vec<(OpId, char)> {
    let mut out = Vec::new();
    for segment in structure.blocks.iter().flat_map(|b| &b.segments) {
        let Some(text) = client.doc().read_text(segment.id.text_key()) else {
            continue;
        };
        for (range, span) in text.authored_ranges() {
            for (i, (at, c)) in text.as_str()[range.clone()].char_indices().enumerate() {
                if segment.range.contains(&(range.start + at)) {
                    out.push((OpId::new(span.id.peer, span.id.seq + i as u64), c));
                }
            }
        }
    }
    out
}
