//! Editing a field whose text takes several lines: caret, selection, pointer, and keys follow the
//! lines on screen, also where bold letters move them.

use nativeview_abi::{ColorRgba, EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
use nativeview_backend_skia::{
    EditKeyInput, EditKeyOutcome, PixelBuffer, RetainedEditHost, SkiaBackend, TextExchange,
};
use nativeview_engine::{InMemoryTextExchange, LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, TextRes};
use nativeview_tables::tables::{Interaction, Layout, Typography};
use nativeview_text_input::editing::field::FieldText;
use nativeview_text_input::{TextInput, TextInputSpan, TextInputSpanFlags, TextInputSpans};
use nativeview_text_input_skia::TextInputSkiaSystem;

mod alignment;
mod viewport;

const SHIFT: EventFlags = EventFlags::MOD_SHIFT;
const NONE: EventFlags = EventFlags::EMPTY;
const LONG: &str =
    "The full price is due within fourteen days of the invoice being received by them.";

struct Field {
    store: NodeStore,
    backend: SkiaBackend,
    system: TextInputSkiaSystem,
    node: NodeId,
    clipboard: InMemoryTextExchange,
}

#[derive(Default)]
struct Setup<'a> {
    single: bool,
    secure: bool,
    height: f32,
    bold: Option<(u32, u32)>,
    family: Option<&'a str>,
}

fn field(value: &str, setup: Setup<'_>) -> Field {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        let height = if setup.height > 0.0 {
            setup.height
        } else {
            200.0
        };
        tx.edit::<Layout>(node)
            .width(Length::points(216.0))
            .height(Length::points(height))
            .padding_left(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_top(Length::points(10.0));
        tx.edit::<Interaction>(node).focusable(true);
        let typography = tx
            .edit::<Typography>(node)
            .font_size(16.0)
            .color(Rgba::WHITE);
        if let Some(family) = setup.family {
            typography.font_family_with(|out| TextRes::write_str(out, family));
        }
        let edit = tx
            .edit::<TextInput>(node)
            .value(value)
            .multiline(!setup.single)
            .secure(setup.secure);
        if let Some((start_byte, end_byte)) = setup.bold {
            let bold = TextInputSpan {
                start_byte,
                end_byte,
                color_rgba: 0,
                background_rgba: 0,
                font_weight: 800,
                flags: TextInputSpanFlags::EMPTY,
            };
            let mut spans = TextInputSpans::new();
            spans.push(bold);
            edit.spans(Some(&spans));
        }
        tx.commit_into(&mut changes);
        node
    };
    let system = TextInputSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(system.clone());
    let viewport = Viewport {
        width: 240.0,
        height: 240.0,
        scale_factor: 1.0,
    };
    backend.set_viewport(SurfaceId::ROOT, viewport);
    backend.commit(&store, &changes).expect("commit");
    backend.set_focused_node(&store, Some(node));
    Field {
        store,
        backend,
        system,
        node,
        clipboard: InMemoryTextExchange::default(),
    }
}

impl Field {
    fn read<R>(&self, read: impl FnOnce(&FieldText<'_>) -> R) -> R {
        let rect = self
            .backend
            .visual_rect_of(&self.store, self.node)
            .expect("rect");
        self.system
            .controller()
            .with_field_text(
                &self.store,
                self.backend.text_engine(),
                self.node,
                rect,
                read,
            )
            .expect("text input")
    }

    fn put(&self, anchor: usize, caret: usize) {
        self.system
            .set_caret_and_selection(&self.store, caret, anchor);
    }

    fn selection(&self) -> (usize, usize) {
        let focus = self.system.focus_state();
        (focus.selection_anchor, focus.caret_byte_index.raw())
    }

    fn caret(&self) -> LayoutRect {
        self.backend.ime_cursor_rect(&self.store).expect("caret")
    }

    fn value(&self) -> String {
        self.system
            .controller()
            .value(&self.store, self.node)
            .expect("value")
    }

    fn press(&mut self, key: &str, flags: EventFlags) -> EditKeyOutcome {
        let mut events = EventBatchBuf::new();
        let input = EditKeyInput {
            key,
            code: key,
            text: None,
            flags,
        };
        self.backend
            .handle_focused_key(
                &self.store,
                SurfaceId::ROOT,
                TimestampUs(1),
                input,
                &mut self.clipboard,
                &mut events,
            )
            .expect("focused")
    }

    fn point(&mut self, down: bool, x: f32, y: f32) {
        let mut events = EventBatchBuf::new();
        if down {
            self.backend.handle_focused_pointer_down(
                &self.store,
                SurfaceId::ROOT,
                TimestampUs(1),
                Some(self.node),
                x,
                y,
                1,
                &mut events,
            );
        } else {
            self.backend.handle_focused_pointer_move(
                &self.store,
                SurfaceId::ROOT,
                TimestampUs(1),
                x,
                y,
                &mut events,
            );
        }
    }

    fn pixels(&mut self) -> PixelBuffer {
        let mut buffer = PixelBuffer::new(240, 240);
        self.backend
            .rasterize_with_store(&self.store, &mut buffer, ColorRgba::BLACK);
        buffer
    }

    /// Start of every line on screen.
    fn line_starts(&self) -> Vec<usize> {
        self.read(|text| {
            let mut out = vec![0];
            while let Some(&last) = out.last() {
                let Some(next) = text.next_line(last, true, f32::MIN) else {
                    break;
                };
                out.push(next);
            }
            out
        })
    }
}

#[test]
fn the_caret_stands_on_its_line() {
    let f = field("one\ntwo\n\nfour", Setup::default());
    let mut tops = Vec::new();
    for at in [0, 4, 8, 9] {
        f.put(at, at);
        let caret = f.caret();
        assert!((caret.x - 8.0).abs() <= 1.0, "{at}: {caret:?}");
        tops.push(caret.y);
    }
    assert!((tops[0] - 10.0).abs() <= 1.0, "{tops:?}");
    assert!(tops.windows(2).all(|t| t[1] - t[0] > 16.0), "{tops:?}");
}

#[test]
fn a_pointer_hits_the_character_under_it_on_every_line() {
    for bold in [None, Some((4, 60))] {
        let mut f = field(
            LONG,
            Setup {
                bold,
                ..Setup::default()
            },
        );
        assert!(f.line_starts().len() >= 3);
        for at in 0..=LONG.len() {
            let caret = f.read(|text| text.caret(at));
            f.point(true, caret.x, caret.y + caret.height * 0.5);
            assert_eq!(f.selection(), (at, at), "bold {bold:?}");
        }
        f.point(true, 9.0, 12.0);
        f.point(false, 9.0, 12.0 + 2.0 * f.caret().height);
        assert_eq!(f.selection(), (0, f.line_starts()[2]));
    }
}

#[test]
fn up_and_down_keep_to_the_place_across_a_shorter_line() {
    let mut f = field("a long first line\nab\nanother long line", Setup::default());
    f.put(12, 12);
    let x = f.caret().x;
    f.press("ArrowDown", NONE);
    assert_eq!(f.selection(), (20, 20));
    f.press("ArrowDown", NONE);
    assert!((f.caret().x - x).abs() < 8.0);
    let third = f.selection().1;
    f.press("ArrowUp", NONE);
    f.press("ArrowUp", NONE);
    assert_eq!(f.selection(), (12, 12));
    // Another key ends that.
    f.press("ArrowDown", NONE);
    f.press("ArrowLeft", NONE);
    f.press("ArrowDown", NONE);
    assert_eq!(f.selection(), (22, 22));
    assert_ne!(third, 22);
}

#[test]
fn up_from_the_first_line_goes_to_the_start_and_down_from_the_last_to_the_end() {
    let mut f = field("first\nlast", Setup::default());
    f.put(3, 3);
    f.press("ArrowUp", NONE);
    assert_eq!(f.selection(), (0, 0));
    assert_eq!(f.press("ArrowUp", NONE), EditKeyOutcome::Ignored);
    f.put(8, 8);
    f.press("ArrowDown", SHIFT);
    assert_eq!(f.selection(), (8, 10));
    assert_eq!(f.press("ArrowDown", SHIFT), EditKeyOutcome::Ignored);
    // Without Shift the selection collapses, also at the end.
    f.press("ArrowDown", NONE);
    assert_eq!(f.selection(), (10, 10));
}

#[test]
fn a_single_line_leaves_up_and_down_to_the_app() {
    let mut f = field(
        "one",
        Setup {
            single: true,
            height: 30.0,
            ..Setup::default()
        },
    );
    assert_eq!(f.press("ArrowUp", NONE), EditKeyOutcome::ForwardKeydown);
    assert_eq!(f.press("ArrowDown", NONE), EditKeyOutcome::ForwardKeydown);
}

#[test]
fn home_and_end_stay_on_the_line_on_screen() {
    let mut f = field(LONG, Setup::default());
    let starts = f.line_starts();
    let inside = starts[1] + 3;
    f.put(inside, inside);
    let top = f.caret().y;
    f.press("Home", NONE);
    assert_eq!(f.selection().1, starts[1]);
    f.press("End", SHIFT);
    assert_eq!(f.selection().0, starts[1]);
    assert_eq!(
        f.selection().1,
        starts[2] - 1,
        "before the space at which the line wraps"
    );
    assert_eq!(f.caret().y, top);
    f.press("End", EventFlags::MOD_CTRL);
    assert_eq!(f.selection().1, LONG.len());
    f.press("ArrowUp", EventFlags::MOD_META);
    assert_eq!(f.selection().1, 0);
}

#[test]
fn words_are_moved_over_and_deleted_as_one() {
    let mut f = field("Zahlung, binnen 14 Tagen", Setup::default());
    let alt = EventFlags::MOD_ALT;
    f.put(0, 0);
    let mut stops = Vec::new();
    for _ in 0..5 {
        f.press("ArrowRight", alt);
        stops.push(f.selection().1);
    }
    assert_eq!(stops, [7, 15, 18, 24, 24]);
    f.press("ArrowLeft", alt | SHIFT);
    assert_eq!(f.selection(), (24, 19));
    f.put(18, 18);
    f.press("Backspace", EventFlags::MOD_CTRL);
    assert_eq!(f.value(), "Zahlung, binnen  Tagen");
    f.press("Delete", alt);
    assert_eq!(f.value(), "Zahlung, binnen ");
    f.press("Backspace", EventFlags::MOD_META);
    assert_eq!(f.value(), "");
    assert_eq!(f.press("Backspace", alt), EditKeyOutcome::Ignored);
}

#[test]
fn command_backspace_deletes_to_the_line_start_then_the_break() {
    let mut f = field("one\ntwo", Setup::default());
    f.put(6, 6);
    f.press("Backspace", EventFlags::MOD_META);
    assert_eq!(f.value(), "one\no");
    f.press("Backspace", EventFlags::MOD_META);
    assert_eq!(f.value(), "oneo");
}

#[test]
fn a_password_does_not_tell_where_its_words_end() {
    let mut f = field(
        "two words",
        Setup {
            single: true,
            secure: true,
            height: 30.0,
            ..Setup::default()
        },
    );
    f.put(9, 9);
    f.press("ArrowLeft", EventFlags::MOD_ALT);
    assert_eq!(f.selection(), (0, 0));
    f.put(6, 6);
    f.press("Backspace", EventFlags::MOD_ALT);
    assert_eq!(f.value(), "rds");
}

#[test]
fn a_selection_covers_every_line_it_reaches() {
    let f = field("one\n\nthree\nfour", Setup::default());
    let boxes = f.read(|text| text.boxes(1..7));
    assert_eq!(boxes.len(), 3);
    assert!(
        boxes.windows(2).all(|b| b[1].y > b[0].y + 16.0),
        "{boxes:?}"
    );
    assert!(
        boxes.iter().all(|b| b.width > 1.0 && b.x >= 8.0),
        "{boxes:?}"
    );
}

#[test]
fn the_caret_of_a_tall_text_scrolls_into_view_and_hits_follow() {
    let mut f = field(
        "1\n2\n3\n4\n5\n6",
        Setup {
            height: 60.0,
            ..Setup::default()
        },
    );
    f.put(0, 0);
    let top = f.caret().y;
    f.put(10, 10);
    let caret = f.caret();
    assert!(caret.y + caret.height <= 61.0, "{caret:?}");
    f.point(true, 9.0, top + 2.0);
    assert_eq!(f.selection().1, 6, "the line that now stands on top");
}

#[test]
fn composed_text_wraps_with_the_line_and_the_input_method_stands_below_it() {
    let f = field("one\ntwo", Setup::default());
    f.put(7, 7);
    let line = f.caret();
    let preedit = "にほんご";
    f.system
        .set_ime_preedit(Some(preedit.into()), Some((0, preedit.len())));
    let ime = f.caret();
    assert!(
        (ime.y - line.y).abs() <= 1.0 && (ime.x - line.x).abs() <= 2.0,
        "{ime:?} {line:?}"
    );
    let (caret, hit) = f.read(|text| (text.caret(7), text.hit(200.0, line.y + 2.0)));
    assert!(caret.x > ime.x + 40.0);
    assert_eq!(hit, 7);
    f.system.set_ime_preedit(Some(preedit.into()), Some((0, 0)));
    let start_caret = f.read(|text| text.caret(7));
    assert!((start_caret.x - ime.x).abs() <= 2.0, "{start_caret:?} {ime:?}");
}

/// The caret stands where the painted letters end: the ink of a line reaches up to it, not past it.
#[test]
fn caret_and_painted_letters_agree_in_bold_and_in_another_family() {
    for (bold, family) in [
        (None, None),
        (Some((0, 12)), None),
        (None, Some("Georgia")),
        (Some((3, 9)), Some("Courier New")),
    ] {
        let text = "Hamburg mwww";
        let mut f = field(
            text,
            Setup {
                bold,
                family,
                ..Setup::default()
            },
        );
        let caret = f.read(|t| t.caret(text.len()));
        f.backend.set_focused_node(&f.store, None);
        let pixels = f.pixels();
        let ink = (0..240)
            .rev()
            .find(|&x| (8..32).any(|y| (pixels.pixels()[y * 240 + x] >> 8) & 0xff > 60))
            .expect("ink") as f32;
        assert!(
            (caret.x - ink).abs() < 3.0,
            "{bold:?} {family:?}: caret {} ink {ink}",
            caret.x
        );
    }
}

#[test]
fn copy_takes_the_lines_selected_with_the_keyboard() {
    let mut f = field("one\ntwo\nthree", Setup::default());
    f.put(1, 1);
    f.press("ArrowDown", SHIFT);
    f.press("c", EventFlags::MOD_META);
    assert_eq!(f.clipboard.get_text().as_deref(), Some("ne\nt"));
}
