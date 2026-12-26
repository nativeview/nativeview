//! A small editor on a [`TextRegion`]: blocks of text, every command answered at once.

use std::path::Path;

use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId, ValidatedEvents};
use nativeview_backend_skia_desktop::{DesktopApp, DesktopHostError, DesktopSession};
use nativeview_engine::{InMemoryTextExchange, LayoutRect, Viewport};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Interaction, Layout, Typography, register_core_tables,
};
use nativeview_text_input::{
    RegionCommand, RegionSelection, TextCommand, TextInput, TextInputEvent, TextPlace, TextRegion,
    TextRegionEvent, text_input_event,
};
use nativeview_text_input_skia::TextInputSkiaSystem;
use winit::event::Ime;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const REGION: NodeId = NodeId::new(3, 0);
const NONE: ModifiersState = ModifiersState::empty();
const SHIFT: ModifiersState = ModifiersState::SHIFT;
const CMD: ModifiersState = ModifiersState::SUPER;

type Place = (usize, u32);

struct Editor {
    /// Raw id of the node and the text of every block.
    blocks: Vec<(u32, String)>,
    next: u32,
    read_only: bool,
    /// Answers commands; otherwise only writes them down.
    answers: bool,
    asked: Vec<(TextCommand, Place, Place, String)>,
    selection: Option<(Place, Place)>,
    wanted: Option<(Place, Place)>,
    selection_gen: u32,
    gone: Vec<u32>,
    store: NodeStore,
    encoder: WireEncoder,
    frame: Vec<u8>,
}

impl Editor {
    fn new(texts: &[&str]) -> Self {
        register_core_tables();
        let ids = 10..;
        Self {
            blocks: ids.zip(texts.iter().map(|&t| t.to_owned())).collect(),
            next: 10 + texts.len() as u32,
            read_only: false,
            answers: true,
            asked: Vec::new(),
            selection: None,
            wanted: None,
            selection_gen: 0,
            gone: Vec::new(),
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            frame: Vec::new(),
        }
    }

    fn at(&self, place: TextPlace) -> Place {
        let is = |(id, _): &(u32, String)| NodeId::new(*id, 0) == place.field;
        (
            self.blocks.iter().position(is).expect("a block"),
            place.offset,
        )
    }

    /// Puts text in place of a range; every line is a block.
    fn replace(&mut self, from: Place, to: Place, text: &str) {
        let head = self.blocks[from.0].1[..from.1 as usize].to_owned();
        let tail = self.blocks[to.0].1[to.1 as usize..].to_owned();
        self.gone
            .extend(self.blocks.drain(from.0 + 1..=to.0).map(|b| b.0));
        let whole = format!("{head}{text}{tail}");
        let lines: Vec<&str> = whole.split('\n').collect();
        for (ix, line) in lines.iter().enumerate() {
            if ix == 0 {
                self.blocks[from.0].1 = (*line).to_owned();
            } else {
                self.blocks
                    .insert(from.0 + ix, (self.next, (*line).to_owned()));
                self.next += 1;
            }
        }
        let last = from.0 + lines.len() - 1;
        let caret = (last, (lines[lines.len() - 1].len() - tail.len()) as u32);
        self.want(caret, caret);
    }

    fn want(&mut self, anchor: Place, focus: Place) {
        self.wanted = Some((anchor, focus));
        self.selection_gen += 1;
    }
}

impl DesktopApp for Editor {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _: FrameId) -> &[u8] {
        let mut changes = ChangeSet::default();
        let fresh = !self.store.is_live(REGION);
        let missing: Vec<u32> = self
            .blocks
            .iter()
            .map(|b| b.0)
            .filter(|&id| !self.store.is_live(NodeId::new(id, 0)))
            .collect();
        let mut tx = self.store.tx();
        if fresh {
            for id in [1, 2, 3] {
                let _ = tx.create_at(NodeId::new(id, 0));
            }
            tx.set_children(NodeId::ROOT, &[REGION]);
            tx.edit::<Layout>(REGION)
                .width(Length::points(280.0))
                .flex_direction(FlexDirection::Column)
                .row_gap(Length::points(10.0));
            tx.edit::<Interaction>(REGION)
                .focusable(true)
                .captures_text_keys(true);
            tx.edit::<TextRegion>(REGION)
                .listen(TextRegionEvent::Command)
                .listen(TextRegionEvent::SelectionChange);
        }
        for id in missing {
            let id = NodeId::new(id, 0);
            let _ = tx.create_at(id);
            tx.edit::<Layout>(id).height(Length::points(24.0));
            tx.edit::<Typography>(id).font_size(14.0);
            tx.edit::<TextInput>(id)
                .rich(true)
                .multiline(true)
                .listen(TextInputEvent::Change);
        }
        let rows: Vec<NodeId> = self.blocks.iter().map(|b| NodeId::new(b.0, 0)).collect();
        tx.set_children(REGION, &rows);
        for id in self.gone.drain(..) {
            tx.remove(NodeId::new(id, 0));
        }
        for (id, text) in &self.blocks {
            tx.edit::<TextInput>(NodeId::new(*id, 0)).value(text);
        }
        let row = tx.edit::<TextRegion>(REGION).read_only(self.read_only);
        if let Some((a, f)) = self.wanted {
            row.anchor_field(rows[a.0].raw())
                .anchor_offset(a.1)
                .focus_field(rows[f.0].raw())
                .focus_offset(f.1)
                .selection_gen(self.selection_gen);
        }
        tx.commit_into(&mut changes);
        self.frame.clear();
        self.encoder.encode(&self.store, &changes, &mut self.frame);
        &self.frame
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled = false;
        for ev in events.iter() {
            if let Some(c) = RegionCommand::of(&ev) {
                let (from, to) = (self.at(c.range.anchor), self.at(c.range.focus));
                self.asked.push((c.command, from, to, c.text.to_owned()));
                if self.answers {
                    match c.command {
                        TextCommand::Insert | TextCommand::Paste => self.replace(from, to, c.text),
                        TextCommand::Delete | TextCommand::Cut if from != to => {
                            self.replace(from, to, "")
                        }
                        _ => {}
                    }
                }
            } else if let Some(s) = RegionSelection::of(&ev) {
                self.selection = Some((self.at(s.anchor), self.at(s.focus)));
            } else if text_input_event(&ev) == Some(TextInputEvent::Change) {
                let ix = self.at(TextPlace::new(ev.node(), 0)).0;
                ev.text().clone_into(&mut self.blocks[ix].1);
            } else {
                continue;
            }
            handled = true;
        }
        handled
    }

    fn apply_hot_patch(&mut self, _: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _: &Path, _: SurfaceId, _: u64, _: u64, _: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

struct Page {
    session: DesktopSession<Editor>,
    text: TextInputSkiaSystem,
}

impl Page {
    fn new(texts: &[&str]) -> Self {
        let viewport = Viewport {
            width: 320.0,
            height: 300.0,
            scale_factor: 1.0,
        };
        let text = TextInputSkiaSystem::new();
        let mut session = DesktopSession::new(
            Editor::new(texts),
            SurfaceId::ROOT,
            viewport,
            ColorRgba::WHITE,
            false,
        )
        .with_text_exchange(Box::new(InMemoryTextExchange::new()));
        session.backend_mut().register_table_system(text.clone());
        session.render_and_rasterize().expect("render");
        let mut page = Self { session, text };
        page.click(0, 0.0);
        page
    }

    fn rect(&self, block: usize) -> LayoutRect {
        let id = NodeId::new(self.session.app().blocks[block].0, 0);
        self.session.layout_of(id).expect("laid out")
    }

    fn click(&mut self, block: usize, x: f32) {
        let r = self.rect(block);
        self.session
            .handle_click_logical(r.x + x, r.y + 8.0)
            .expect("click");
        self.session.handle_pointer_up_logical();
    }

    fn key(&mut self, key: NamedKey, modifiers: ModifiersState) {
        self.session
            .handle_keyboard_input(&Key::Named(key), None, modifiers)
            .expect("key");
    }

    fn letter(&mut self, text: &str, modifiers: ModifiersState) {
        let typed = (modifiers == NONE).then_some(text);
        self.session
            .handle_keyboard_input(&Key::Character(text.into()), typed, modifiers)
            .expect("key");
    }

    fn select(&mut self, anchor: Place, focus: Place) {
        self.session.app_mut().want(anchor, focus);
        self.session.render_and_rasterize().expect("render");
        assert_eq!(self.now(), (anchor, focus));
    }

    /// The selection the host has.
    fn now(&self) -> (Place, Place) {
        let app = self.session.app();
        let found = self
            .text
            .controller()
            .region_selection()
            .expect("selection");
        (app.at(found.anchor), app.at(found.focus))
    }

    fn texts(&self) -> Vec<&str> {
        self.session
            .app()
            .blocks
            .iter()
            .map(|b| b.1.as_str())
            .collect()
    }

    fn asked(&mut self) -> Vec<(TextCommand, Place, Place, String)> {
        std::mem::take(&mut self.session.app_mut().asked)
    }

    fn clipboard(&mut self) -> Option<String> {
        self.session.text_exchange_mut().get_text()
    }
}

fn caret(at: Place) -> (Place, Place) {
    (at, at)
}

#[test]
fn the_region_has_the_focus_and_a_field_the_caret() {
    let mut page = Page::new(&["one", "two", "three"]);
    assert_eq!(page.session.backend().focused_node(), Some(REGION));
    assert_eq!(page.now(), caret((0, 0)));
    page.click(1, 200.0);
    assert_eq!(page.now(), caret((1, 3)));
    assert_eq!(page.session.app().selection, Some(caret((1, 3))));
    page.letter("X", NONE);
    assert_eq!(page.texts(), ["one", "twoX", "three"]);
    page.key(NamedKey::Enter, SHIFT);
    page.key(NamedKey::Backspace, NONE);
    assert_eq!(page.texts(), ["one", "twoX", "three"]);
    assert_eq!(page.asked(), [], "typing in one field is a change of it");
}

#[test]
fn arrows_cross_from_field_to_field() {
    let mut page = Page::new(&["one", "", "three"]);
    page.select((0, 3), (0, 3));
    for (key, modifiers, to) in [
        (NamedKey::ArrowRight, NONE, caret((1, 0))),
        (NamedKey::ArrowRight, NONE, caret((2, 0))),
        (NamedKey::ArrowLeft, NONE, caret((1, 0))),
        (NamedKey::ArrowLeft, NONE, caret((0, 3))),
        // At the same place across a shorter line.
        (NamedKey::ArrowDown, NONE, caret((1, 0))),
        (NamedKey::ArrowUp, NONE, caret((0, 3))),
        (NamedKey::ArrowUp, NONE, caret((0, 0))),
        (NamedKey::ArrowDown, CMD, caret((2, 5))),
        (NamedKey::ArrowDown, NONE, caret((2, 5))),
        (NamedKey::ArrowLeft, SHIFT, ((2, 5), (2, 4))),
        (NamedKey::ArrowUp, SHIFT, ((2, 5), (1, 0))),
        (NamedKey::ArrowLeft, SHIFT, ((2, 5), (0, 3))),
        // Without Shift, an arrow leaves the selection at its edge.
        (NamedKey::ArrowRight, NONE, caret((2, 5))),
        (NamedKey::ArrowUp, CMD, caret((0, 0))),
        (NamedKey::ArrowLeft, NONE, caret((0, 0))),
    ] {
        page.key(key, modifiers);
        assert_eq!(page.now(), to, "{key:?} {modifiers:?}");
        assert_eq!(page.session.app().selection, Some(to), "the app knows");
    }
}

#[test]
fn up_and_down_keep_to_the_horizontal_place() {
    let mut page = Page::new(&["wide enough", "a", "wide enough"]);
    page.select((0, 7), (0, 7));
    page.key(NamedKey::ArrowDown, NONE);
    assert_eq!(page.now(), caret((1, 1)));
    page.key(NamedKey::ArrowDown, NONE);
    assert_eq!(page.now(), caret((2, 7)));
}

#[test]
fn enter_parts_and_the_edges_join() {
    let mut page = Page::new(&["one", "two"]);
    page.select((0, 2), (0, 2));
    page.key(NamedKey::Enter, NONE);
    assert_eq!(page.texts(), ["on", "e", "two"]);
    assert_eq!(page.now(), caret((1, 0)));
    page.key(NamedKey::Backspace, NONE);
    assert_eq!(page.texts(), ["one", "two"]);
    assert_eq!(page.now(), caret((0, 2)));
    page.key(NamedKey::End, NONE);
    page.key(NamedKey::Delete, NONE);
    assert_eq!(page.texts(), ["onetwo"]);
    page.asked();
    // At the very start there is nothing to join, and the app hears of it.
    page.select((0, 0), (0, 0));
    page.key(NamedKey::Backspace, NONE);
    assert_eq!(
        page.asked(),
        [(TextCommand::Delete, (0, 0), (0, 0), String::new())]
    );
}

#[test]
fn a_selection_over_fields_is_replaced_deleted_copied_and_cut() {
    for (anchor, focus) in [((0, 1), (2, 2)), ((2, 2), (0, 1))] {
        let mut page = Page::new(&["one", "two", "three"]);
        page.select(anchor, focus);
        assert_eq!(page.session.selected_text().as_deref(), Some("ne\ntwo\nth"));
        page.letter("c", CMD);
        assert_eq!(page.clipboard().as_deref(), Some("ne\ntwo\nth"));
        page.letter("X", NONE);
        assert_eq!(page.texts(), ["oXree"]);
        assert_eq!(page.now(), caret((0, 2)));
        page.letter("v", CMD);
        assert_eq!(page.texts(), ["oXne", "two", "three"]);
        page.letter("a", CMD);
        assert_eq!(page.now(), ((0, 0), (2, 5)));
        page.letter("x", CMD);
        assert_eq!(page.texts(), [""]);
        assert_eq!(page.clipboard().as_deref(), Some("oXne\ntwo\nthree"));
    }
}

/// Every field a selection covers is painted again, and once more when it is gone.
#[test]
fn a_selection_is_painted_in_every_field_it_covers() {
    let mut page = Page::new(&["one", "", "two", "three"]);
    page.key(NamedKey::ArrowDown, CMD);
    let look = |page: &Page, block: usize| -> Vec<u32> {
        let (r, buffer) = (page.rect(block), page.session.pixel_buffer());
        let width = buffer.width() as usize;
        let rows = r.y as usize..(r.y + r.height) as usize;
        let line = |y: usize| y * width + r.x as usize..y * width + (r.x + r.width) as usize;
        rows.flat_map(|y| buffer.pixels()[line(y)].to_vec())
            .collect()
    };
    let before: Vec<_> = (0..4).map(|block| look(&page, block)).collect();
    page.key(NamedKey::ArrowUp, SHIFT);
    page.key(NamedKey::ArrowUp, SHIFT);
    assert_eq!(page.now(), ((3, 5), (1, 0)));
    let changed: Vec<_> = (0..4).map(|b| look(&page, b) != before[b]).collect();
    assert_eq!(changed, [false, true, true, true]);
    page.key(NamedKey::ArrowDown, CMD);
    for (block, before) in before.iter().enumerate() {
        assert!(
            look(&page, block) == *before,
            "field {block} looks as before"
        );
    }
}

#[test]
fn undo_and_redo_are_for_the_app() {
    let mut page = Page::new(&["one"]);
    page.letter("z", CMD);
    page.letter("z", CMD | SHIFT);
    let asked: Vec<_> = page.asked().into_iter().map(|a| a.0).collect();
    assert_eq!(asked, [TextCommand::Undo, TextCommand::Redo]);
}

#[test]
fn the_mouse_selects_over_fields() {
    let mut page = Page::new(&["one", "two", "three"]);
    let (from, to) = (page.rect(0), page.rect(2));
    // Not twice at the same place, which would select a word.
    page.click(2, 0.0);
    page.session
        .handle_pointer_down_logical(from.x, from.y + 8.0, 0, NONE)
        .expect("down");
    page.session
        .handle_pointer_move_logical(to.x + 200.0, to.y + 8.0)
        .expect("move");
    assert_eq!(page.now(), ((0, 0), (2, 5)));
    // Below the last field, and back between two.
    page.session
        .handle_pointer_move_logical(to.x, to.y + 200.0)
        .expect("move");
    assert_eq!(page.now(), ((0, 0), (2, 0)));
    page.session
        .handle_pointer_move_logical(from.x + 200.0, from.y + from.height + 1.0)
        .expect("move");
    assert_eq!(page.now(), ((0, 0), (0, 3)));
    page.session.handle_pointer_up_logical();
    page.session
        .handle_pointer_move_logical(to.x, to.y + 8.0)
        .expect("move");
    assert_eq!(page.now(), ((0, 0), (0, 3)), "the button is up");
}

/// Composed text goes into one field.
#[test]
fn a_composition_over_fields_deletes_them_first() {
    let mut page = Page::new(&["one", "two", "three"]);
    page.select((0, 1), (2, 2));
    page.session
        .handle_ime(&Ime::Preedit("に".into(), Some((0, 3))))
        .expect("ime");
    assert_eq!(page.texts(), ["oree"]);
    page.session
        .handle_ime(&Ime::Commit("日本".into()))
        .expect("ime");
    assert_eq!(page.texts(), ["o日本ree"]);
    assert_eq!(page.now(), caret((0, 7)));
    // A dead key brings its letter without composing.
    page.select((0, 0), (0, 0));
    page.key(NamedKey::Enter, NONE);
    page.select((0, 0), (1, 1));
    page.session
        .handle_ime(&Ime::Commit("é".into()))
        .expect("ime");
    assert_eq!(page.texts(), ["é日本ree"]);
}

#[test]
fn the_selection_survives_what_others_do() {
    let mut page = Page::new(&["one", "two", "three"]);
    page.select((0, 1), (2, 2));
    // Somebody shortens the last block and removes the first.
    let app = page.session.app_mut();
    app.wanted = None;
    app.blocks[2].1 = "t".to_owned();
    let gone = app.blocks.remove(0).0;
    app.gone.push(gone);
    page.session.render_and_rasterize().expect("render");
    assert_eq!(page.now(), caret((1, 1)));
    // The block with the caret goes: the caret stays near.
    let app = page.session.app_mut();
    let gone = app.blocks.remove(1).0;
    app.gone.push(gone);
    page.session.render_and_rasterize().expect("render");
    assert_eq!(page.now(), caret((0, 0)));
    page.letter("X", NONE);
    assert_eq!(page.texts(), ["Xtwo"]);
}

#[test]
fn a_region_to_read_can_be_copied_and_not_changed() {
    let mut page = Page::new(&["one", "two"]);
    page.session.app_mut().read_only = true;
    page.select((0, 1), (1, 1));
    page.letter("c", CMD);
    assert_eq!(page.clipboard().as_deref(), Some("ne\nt"));
    page.asked();
    page.letter("X", NONE);
    page.letter("x", CMD);
    page.letter("v", CMD);
    page.letter("z", CMD);
    page.key(NamedKey::Backspace, NONE);
    page.key(NamedKey::Enter, NONE);
    page.session
        .handle_ime(&Ime::Commit("é".into()))
        .expect("ime");
    assert_eq!((page.asked(), page.texts()), (vec![], vec!["one", "two"]));
}
