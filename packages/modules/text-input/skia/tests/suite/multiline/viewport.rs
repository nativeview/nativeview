//! Editing after a change of viewport, line or writing direction.

use super::*;
use nativeview_layout::HeuristicTextMeasurer;
use nativeview_tables::tables::{Direction, TextAlign};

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
