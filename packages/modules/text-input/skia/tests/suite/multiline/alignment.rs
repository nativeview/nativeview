//! Aligned fields use the same positions for pixels, editing and IME queries.

use super::*;
use nativeview_tables::tables::{Direction, TextAlign};

impl Field {
    pub(super) fn align(&mut self, align: TextAlign, direction: Direction) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        tx.edit::<Typography>(self.node).text_align(align);
        tx.edit::<Layout>(self.node).direction(direction);
        tx.commit_into(&mut changes);
        self.backend
            .commit(&self.store, &changes)
            .expect("commit alignment");
    }
}

fn ink_bounds(pixels: &PixelBuffer, y: f32, height: f32) -> (f32, f32) {
    let ink = |x| {
        (y.ceil() as u32..(y + height).floor() as u32)
            .any(|y| pixels.get_rgb(x, y).expect("ink sample").0 > 85)
    };
    let first = (5..211).find(|&x| ink(x)).expect("first glyph");
    let last = (5..211).rev().find(|&x| ink(x)).expect("last glyph");
    (first as f32, (last + 1) as f32)
}

fn check_position(left: f32, right: f32, fraction: f32, tolerance: f32) {
    let actual = left * (1.0 - fraction) + right * fraction;
    let expected = 8.0 + fraction * 200.0;
    assert!(
        (actual - expected).abs() <= tolerance,
        "{left}..{right}, expected anchor {expected}"
    );
}

#[test]
fn aligned_glyphs_caret_and_selection_use_the_padded_box() {
    use TextAlign::*;
    use nativeview_backend_skia::FOCUS_RING_COLOR;
    for (direction, start, end) in [(Direction::Ltr, 0.0, 1.0), (Direction::Rtl, 1.0, 0.0)] {
        for single in [true, false] {
            let text = if single {
                "Save file"
            } else {
                "Save file\nMap"
            };
            let mut f = field(
                text,
                Setup {
                    single,
                    height: if single { 48.0 } else { 80.0 },
                    ..Setup::default()
                },
            );
            for (align, fraction) in [
                (Center, 0.5),
                (Right, 1.0),
                (Left, 0.0),
                (Start, start),
                (End, end),
            ] {
                f.align(align, direction);
                f.put(0, 4);
                let pixels = f.pixels();
                let caret = f.caret();
                let color = FOCUS_RING_COLOR;
                assert_eq!(
                    pixels.get_rgb(caret.x as u32, (caret.y + 4.0) as u32),
                    Some((color.r, color.g, color.b)),
                );
                let selection = f.read(|t| t.selection_rect(0..4, false, 1.0, 1));
                assert!(!selection.clipped);
                assert!((selection.x + selection.width - caret.x).abs() < 1.0);
                let y = selection.y.ceil() as u32 + 1;
                let highlight = pixels
                    .get_rgb(selection.x as u32 + 4, y)
                    .expect("highlight sample");
                assert!(
                    highlight.2 > highlight.0 + 30,
                    "{selection:?} {highlight:?}"
                );
                assert_eq!(pixels.get_rgb(caret.x as u32 + 4, y), Some((0, 0, 0)));

                for range in [0..9, 10..13].into_iter().take(if single { 1 } else { 2 }) {
                    let line = f.read(|t| t.selection_rect(range.clone(), false, 1.0, 1));
                    check_position(line.x, line.x + line.width, fraction, 0.01);
                    let (left, right) = ink_bounds(&pixels, line.y, line.height);
                    check_position(left, right, fraction, 3.0);
                    let y = line.y + line.height * 0.5;
                    f.point(true, line.x, y);
                    f.point(false, line.x + line.width, y);
                    assert_eq!(f.selection(), (range.start, range.end));
                    f.point(true, line.x + line.width, y);
                    f.point(false, line.x, y);
                    assert_eq!(f.selection(), (range.end, range.start));
                    f.backend.handle_focused_pointer_down(
                        &f.store,
                        SurfaceId::ROOT,
                        TimestampUs(2),
                        Some(f.node),
                        line.x + 8.0,
                        y,
                        2,
                        &mut EventBatchBuf::new(),
                    );
                    assert_eq!(
                        f.selection(),
                        (range.start, (range.start + 4).min(range.end))
                    );
                }
            }
        }
    }
}

#[test]
fn placeholder_and_empty_caret_align_independently_of_the_hint_width() {
    for single in [true, false] {
        let mut f = field(
            "",
            Setup {
                single,
                height: 72.0,
                ..Setup::default()
            },
        );
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<TextInput>(f.node)
            .placeholder(if single { "Name" } else { "Name\nSurname" });
        tx.commit_into(&mut changes);
        f.backend.commit(&f.store, &changes).expect("commit field");
        for (align, fraction) in [
            (TextAlign::Center, 0.5),
            (TextAlign::Start, 1.0),
            (TextAlign::End, 0.0),
        ] {
            f.align(align, Direction::Rtl);
            let caret = f.caret();
            let rect = f.read(|t| t.selection_rect(0..0, false, 1.0, 0));
            assert_eq!(rect.x, caret.x);
            assert!(!rect.clipped && !rect.is_range);
            assert_eq!(caret.x, (8.0_f32 + 200.0 * fraction).min(206.0));
            let pixels = f.pixels();
            for index in 0..if single { 1 } else { 2 } {
                let (left, right) =
                    ink_bounds(&pixels, caret.y + index as f32 * caret.height, caret.height);
                check_position(left, right, fraction, 3.0);
            }
            assert_eq!(f.read(|t| t.hit(124.0, 16.0)), 0);
        }
    }
}

#[test]
fn wrapped_styled_and_rtl_lines_follow_their_own_visual_extent() {
    for value in ["שלום\nאב", LONG] {
        let mut f = field(
            value,
            Setup {
                bold: Some((0, 4)),
                ..Setup::default()
            },
        );
        for (align, fraction) in [
            (TextAlign::Center, 0.5),
            (TextAlign::Right, 1.0),
            (TextAlign::Left, 0.0),
        ] {
            f.align(align, Direction::Rtl);
            let lines = f.read(|t| t.boxes(0..value.len()));
            assert!(lines.len() > 1);
            let pixels = f.pixels();
            for line in lines {
                check_position(line.x, line.x + line.width, fraction, 0.1);
                let (left, right) = ink_bounds(&pixels, line.y, line.height);
                check_position(left, right, fraction, 7.0);
            }
            for at in value.char_indices().map(|(i, _)| i) {
                f.read(|t| {
                    let c = t.caret(at);
                    assert_eq!(
                        t.hit(c.x, c.y + c.height * 0.5),
                        at,
                        "{value} {align:?} {at}: {c:?}"
                    );
                });
            }
        }
    }
}

#[test]
fn aligned_overflow_scrolls_only_for_content_and_keeps_caret_visible() {
    for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
        let mut f = field(
            LONG,
            Setup {
                single: true,
                height: 42.0,
                ..Setup::default()
            },
        );
        f.align(align, Direction::Ltr);
        let mut previous = 8.0;
        for at in 0..=LONG.len() {
            f.put(at, at);
            let caret = f.caret();
            assert!(caret.x >= 8.0 && caret.x + caret.width <= 208.0);
            let (origin, hit) = f.read(|t| (t.origin().0, t.hit(caret.x, caret.y)));
            assert_eq!(hit, at);
            assert!(
                origin <= previous && previous - origin <= 18.0,
                "{previous} -> {origin}"
            );
            previous = origin;
        }
        assert!(previous < 0.0);
        f.put(0, 0);
        assert_eq!(f.caret().x, 8.0);
        f.system
            .set_uncontrolled_value(&f.store, Some("A".into()), 1);
        assert_eq!(f.read(|t| t.origin().0), 8.0);
    }
}

#[test]
fn inherited_alignment_changes_refresh_live_geometry_and_cached_paint() {
    use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend};
    use nativeview_text_input::{TextInputEvent, text_input_selection_rect};
    let mut f = field("Name", Setup::default());
    let mut surface = CpuSkiaSurface::new_with_scale(240, 240, 1.0).expect("surface");
    let mut pixels = PixelBuffer::new(240, 240);
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    tx.edit::<TextInput>(f.node)
        .listen(TextInputEvent::SelectionRect);
    tx.commit_into(&mut changes);
    f.backend.commit(&f.store, &changes).expect("commit field");
    f.put(0, 0);
    for (align, direction, fraction) in [
        (TextAlign::Start, Direction::Ltr, 0.0),
        (TextAlign::Center, Direction::Ltr, 0.5),
        (TextAlign::Start, Direction::Rtl, 1.0),
        (TextAlign::Start, Direction::Ltr, 0.0),
    ] {
        let mut tx = f.store.tx();
        tx.edit::<Typography>(NodeId::ROOT).text_align(align);
        tx.edit::<Layout>(f.node).direction(direction);
        tx.commit_into(&mut changes);
        f.backend.commit(&f.store, &changes).expect("commit field");
        let mut events = EventBatchBuf::new();
        assert!(f.backend.sync_edit_geometry_events(
            &f.store,
            SurfaceId::ROOT,
            TimestampUs(1),
            &mut events
        ));
        let rect = text_input_selection_rect(&events.as_validated().get(0).expect("event"))
            .expect("live rect");
        assert_eq!(rect.x, f.caret().x);
        let (scene, registry) = f.backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(
                scene,
                1.0,
                ColorRgba::BLACK,
                Some((&f.store, registry)),
            )
            .expect("paint");
        surface.copy_to_pixel_buffer(&mut pixels).expect("pixels");
        let (left, right) = ink_bounds(&pixels, rect.y, rect.height);
        check_position(left, right, fraction, 3.0);
    }
}

#[test]
fn clicking_dragging_and_stepping_inside_scrolled_text_preserves_the_visible_run() {
    for align in [TextAlign::Center, TextAlign::Right] {
        let mut f = field(
            LONG,
            Setup {
                single: true,
                height: 42.0,
                ..Setup::default()
            },
        );
        f.align(align, Direction::Ltr);
        f.put(LONG.len(), LONG.len());
        let origin = f.read(|t| t.origin().0);
        let first = f.read(|t| t.caret(LONG.len() - 12));
        let next = f.read(|t| t.caret(LONG.len() - 6));
        assert!(first.x > 8.0 && next.x < 208.0);
        f.point(true, first.x, first.y + 4.0);
        assert_eq!(f.selection().1, LONG.len() - 12);
        assert_eq!(f.read(|t| t.origin().0), origin);
        assert!((f.caret().x - first.x).abs() <= 0.5);
        f.point(false, next.x, next.y + 4.0);
        assert_eq!(f.selection(), (LONG.len() - 12, LONG.len() - 6));
        f.press("ArrowLeft", NONE);
        assert_eq!(f.read(|t| t.origin().0), origin);
        f.press("Home", NONE);
        assert_eq!(f.caret().x, 8.0);
        f.press("End", NONE);
        assert_eq!(f.read(|t| t.origin().0), origin);
    }
}

#[test]
fn empty_lines_and_preedit_use_their_own_alignment() {
    let mut f = field("Name\n\nMap", Setup::default());
    f.align(TextAlign::Right, Direction::Rtl);
    f.put(5, 5);
    let blank = f.caret();
    assert_eq!(blank.x, 206.0);
    let rect = f.read(|t| t.selection_rect(5..6, false, 1.0, 0));
    assert!(rect.is_range && !rect.clipped && rect.width > 0.0);
    assert!((rect.x + rect.width - 208.0).abs() < 0.01);
    f.system.set_ime_preedit(Some("abc".into()), Some((1, 1)));
    let ime = f.caret();
    assert!((ime.y - blank.y).abs() < 1.0);
    assert!((ime.x + ime.width - 208.0).abs() < 0.01);
    let caret = f.read(|t| t.caret(5));
    assert!(caret.x > ime.x && caret.x < blank.x);
    assert_eq!(f.read(|t| t.hit(caret.x, caret.y + 4.0)), 5);
}
