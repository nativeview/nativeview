//! Editing after a change of viewport, line or writing direction.

use super::*;
use nativeview_layout::HeuristicTextMeasurer;
use nativeview_tables::tables::{Direction, TextAlign};

fn check_digits(f: &mut Field, count: usize) {
    let value = f.value();
    let boxes = f.read(|t| {
        let digits = t.selection_rect(0..count, false, 1.0, 0);
        assert!(
            digits.is_range && !digits.clipped && digits.width > 0.0,
            "{value}: {digits:?}"
        );
        let mut boxes = Vec::new();
        for index in 0..count {
            let digit = t.selection_rect(index..index + 1, false, 1.0, 0);
            assert!(digit.width > 0.0 && !digit.clipped, "{value}: {digit:?}");
            let y = digit.y + digit.height * 0.5;
            assert_eq!(t.hit(digit.x + digit.width * 0.2, y), index, "{value}");
            assert_eq!(t.hit(digit.x + digit.width * 0.8, y), index + 1, "{value}");
            assert!(
                (t.caret(index).x - digit.x).abs() < 0.01,
                "{value} {digit:?}"
            );
            boxes.push(digit);
        }
        boxes
    });
    let pixels = f.pixels();
    for digit in boxes {
        let ink = (digit.x.ceil() as u32..(digit.x + digit.width).floor() as u32)
            .flat_map(|x| {
                (digit.y.ceil() as u32..(digit.y + digit.height).floor() as u32)
                    .map(move |y| (x, y))
            })
            .filter(|&(x, y)| pixels.get_rgb(x, y).expect("digit sample").0 > 100)
            .count();
        assert!(ink > 5, "{value}: {ink} pixels in {digit:?}");
    }
}

#[test]
fn leading_digits_are_painted_and_editable_in_mixed_direction_fields() {
    for value in [
        "12 רחוב הרצל",
        "3 פריטים",
        "12 شارع",
        "1234",
        "12 שלום ABC 34",
    ] {
        for single in [true, false] {
            let mut f = field(
                value,
                Setup {
                    single,
                    height: 48.0,
                    ..Setup::default()
                },
            );
            f.align(TextAlign::Start, Direction::Rtl);
            f.backend.set_focused_node(&f.store, None);
            check_digits(&mut f, value.bytes().take_while(u8::is_ascii_digit).count());
        }
    }
}

#[test]
fn leading_digits_typed_after_home_remain_visible_in_overflowing_rtl_text() {
    rtl_overflow_cases(|f, _| {
        f.press("1", NONE);
        f.press("2", NONE);
        assert!(f.value().starts_with("12"));
        assert_eq!(f.selection(), (2, 2));
        check_digits(f, 2);
    });
}

fn overflow_cases(mut check: impl FnMut(&mut Field)) {
    for direction in [Direction::Ltr, Direction::Rtl] {
        for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
            let mut f = field(
                &"W".repeat(81),
                Setup {
                    single: true,
                    height: 40.0,
                    ..Setup::default()
                },
            );
            f.align(align, direction);
            f.put(81, 81);
            assert!(f.read(|t| t.origin().0 < 0.0));
            f.press("Home", NONE);
            assert_eq!(f.selection(), (0, 0));
            check(&mut f);
        }
    }
}

#[test]
fn typing_after_home_keeps_the_prefix_visible() {
    overflow_cases(|f| {
        for (i, key) in ["a", "b", "c", "d"].iter().enumerate() {
            f.press(key, NONE);
            assert_eq!(f.selection().1, i + 1);
            f.read(|t| {
                assert_eq!(t.origin().0, t.rect().x);
                let covered = t.boxes(0..i + 1);
                assert_eq!(covered.len(), 1);
                assert!((covered[0].x + covered[0].width - t.caret(i + 1).x).abs() < 0.01);
            });
        }
    });
}

#[test]
fn preedit_after_home_is_visible_without_an_intervening_paint() {
    overflow_cases(|f| {
        f.system.set_ime_preedit(Some("https".into()), Some((5, 5)));
        f.read(|t| {
            let boxes = t.preedit_boxes();
            assert_eq!(boxes.len(), 1);
            assert_eq!(boxes[0].x, t.rect().x);
            assert!(boxes[0].width > 0.0 && boxes[0].width <= t.rect().width);
        });
    });
}

#[test]
fn vertical_navigation_uses_the_insertion_edge_before_caret_clamping() {
    for last in ["Mail", "ill", "hi"] {
        let value = format!("Save\n{last}");
        let mut f = field(&value, Setup::default());
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Typography>(f.node)
            .font_size(14.0)
            .text_align(TextAlign::Right);
        tx.commit_into(&mut changes);
        f.backend.commit(&f.store, &changes).expect("commit");
        f.put(4, 4);
        f.press("ArrowDown", NONE);
        assert_eq!(f.selection().1, value.len());
        f.press("ArrowUp", SHIFT);
        assert_eq!(f.selection(), (value.len(), 4));
    }
}

#[test]
fn unjustified_last_lines_follow_the_paragraph_start() {
    let value = "שלום\nאב";
    let mut f = field(value, Setup::default());
    for direction in [Direction::Rtl, Direction::Ltr] {
        f.align(TextAlign::Start, direction);
        let start = f.read(|t| t.boxes(0..value.len()));
        f.align(TextAlign::Justify, direction);
        assert_eq!(f.read(|t| t.boxes(0..value.len())), start);
    }
}

#[test]
fn blurred_overflow_shows_the_rtl_start() {
    let value = "שלום ".repeat(20);
    let mut f = field(
        &value,
        Setup {
            single: true,
            height: 48.0,
            ..Setup::default()
        },
    );
    f.align(TextAlign::Start, Direction::Rtl);
    f.backend.set_focused_node(&f.store, None);
    f.read(|t| {
        let r = t.rect();
        assert_eq!(t.hit(r.x + r.width, r.y), 0);
        assert_eq!(t.caret(0).x + t.caret(0).width, r.x + r.width);
        assert!(!t.boxes(0..2).is_empty());
    });
}

#[test]
fn fallback_boxes_stay_on_their_own_line_in_a_long_selection() {
    let value = "ABCD\nA\n".repeat(60);
    let mut f = field(&value, Setup::default());
    f.align(TextAlign::Right, Direction::Ltr);
    let t = FieldText::new(
        &f.store,
        &HeuristicTextMeasurer,
        f.node,
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 216.0,
            height: 4000.0,
        },
        &value,
        None,
    );
    let boxes = t.boxes(0..value.len());
    assert_eq!(boxes.len(), 120);
    for (i, b) in boxes.iter().enumerate() {
        let at = i / 2 * 7 + if i % 2 == 0 { 0 } else { 5 };
        let start = t.caret(at);
        assert!(
            (b.x - start.x).abs() < 0.01 && (b.y - start.y).abs() < 0.01,
            "line {i}: {b:?} vs {start:?}"
        );
        assert!((b.x + b.width - 208.0).abs() < 0.01);
    }
}

fn rtl_overflow_cases(mut check: impl FnMut(&mut Field, &str)) {
    use TextAlign::*;
    for word in ["שלום", "مرحبا"] {
        let value = format!("{word} ").repeat(20);
        for direction in [Direction::Ltr, Direction::Rtl] {
            for align in [Start, End, Left, Right, Center, Justify] {
                let mut f = field(
                    &value,
                    Setup {
                        single: true,
                        height: 44.0,
                        ..Setup::default()
                    },
                );
                f.align(align, direction);
                f.put(value.len(), value.len());
                f.press("Home", NONE);
                assert_eq!(f.selection(), (0, 0));
                check(&mut f, word);
            }
        }
    }
}

#[test]
fn rtl_overflow_reveals_inserted_words_after_home() {
    rtl_overflow_cases(|f, word| {
        let mut events = EventBatchBuf::new();
        f.backend.handle_focused_ime(
            &f.store,
            SurfaceId::ROOT,
            TimestampUs(2),
            nativeview_layout::EditImeEvent::Commit(word),
            &mut events,
        );
        assert!(f.value().starts_with(&format!("{word}{word}")));
        f.read(|t| {
            let inserted = t.selection_rect(0..word.len(), false, 1.0, 0);
            assert!(
                inserted.is_range && !inserted.clipped && inserted.width > 0.0,
                "{word}: {inserted:?}"
            );
            let caret = t.caret(word.len());
            assert!(
                (caret.x - inserted.x).abs() < 0.01,
                "{caret:?} {inserted:?}"
            );
        });
    });
}

#[test]
fn latin_prefix_in_an_overflowing_rtl_line_remains_visible() {
    rtl_overflow_cases(|f, _| {
        for (i, key) in ["a", "b", "c"].iter().enumerate() {
            f.press(key, NONE);
            f.read(|t| {
                let inserted = t.selection_rect(0..i + 1, false, 1.0, 0);
                assert!(!inserted.clipped && inserted.width > 0.0, "{inserted:?}");
            });
        }
    });
}

#[test]
fn rtl_overflow_reveals_preedit_even_when_its_cursor_is_at_the_start() {
    rtl_overflow_cases(|f, word| {
        for text in ["ne", word] {
            for cursor in [text.len(), 0] {
                f.system
                    .set_ime_preedit(Some(text.into()), Some((cursor, cursor)));
                f.read(|t| {
                    let boxes = t.preedit_boxes();
                    let width: f32 = boxes.iter().map(|b| b.width).sum();
                    let full = FieldText::new(
                        &f.store,
                        f.backend.text_engine(),
                        f.node,
                        LayoutRect {
                            width: 3000.0,
                            height: 44.0,
                            ..LayoutRect::default()
                        },
                        t.shown(),
                        None,
                    );
                    let expected: f32 = full.boxes(0..text.len()).iter().map(|b| b.width).sum();
                    assert!(
                        (width - expected).abs() < 0.1,
                        "{word} / {text}: {width} of {expected}"
                    );
                });
            }
        }
    });
}

#[test]
fn overflowing_rtl_placeholder_starts_at_the_same_edge_as_a_blurred_value() {
    rtl_overflow_cases(|f, word| {
        let hint = format!("{word} ").repeat(20);
        f.backend.set_focused_node(&f.store, None);
        f.read(|t| {
            let placeholder = t.placeholder(f.backend.text_engine(), &hint);
            assert_eq!(placeholder.origin(), t.origin());
            assert!(!placeholder.boxes(0..word.len()).is_empty());
        });
    });
}
