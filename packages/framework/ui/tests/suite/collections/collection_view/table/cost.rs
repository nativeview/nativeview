//! What runs when something changes.

use nativeview_test_support::measure_allocs;

use super::*;

thread_local! {
    /// How often a title was drawn anew, and how often its text was read.
    static DRAWN: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// A table that counts what its first column does.
fn counting() -> Grid {
    let mut sheet = Grid::new(seeing(&["title", "stage", "amount"]), |table| {
        let title = Column::new("title").render(Callback::new(|cell: CellContext| {
            DRAWN.with(|drawn| drawn.set((drawn.get().0 + 1, drawn.get().1)));
            Text(move || {
                DRAWN.with(|drawn| drawn.set((drawn.get().0, drawn.get().1 + 1)));
                cell.value().as_str().unwrap_or_default().to_owned()
            })
            .into_any_view()
        }));
        CollectionView::builder().table(table).test_id("deals").columns(vec![title]).build().into_any_view()
    });
    sheet.add(2_000);
    DRAWN.set((0, 0));
    sheet
}

fn drawn() -> (usize, usize) {
    DRAWN.replace((0, 0))
}

#[test]
fn a_change_in_one_cell_draws_only_that_one() {
    let mut sheet = counting();
    sheet.act(|table| table.set(&"b".into(), "title", &text("Bee")));
    assert_eq!(drawn(), (0, 1));
    sheet.act(|table| table.set(&"b".into(), "amount", &EntityValue::Float(1.0)));
    let (built, _) = drawn();
    assert_eq!(built, 0);
    assert_eq!(sheet.text("deals-cell-1-0"), "Bee");
}

#[test]
fn selecting_and_pointing_draw_no_content() {
    let mut sheet = counting();
    sheet.click("deals-cell-1-0", 1, NONE);
    sheet.key("deals-grid", "ArrowDown");
    sheet.key("deals-grid", "Shift+ArrowRight");
    sheet.pointer("deals-cell-4-0", InteractionEvent::PointerMove, 100.0, y_of(4), NONE);
    sheet.key("deals-grid", "Meta+a");
    assert_eq!(drawn(), (0, 0));
}

#[test]
fn a_scroll_draws_only_what_comes_into_sight() {
    let mut sheet = counting();
    let top = 500.0 * ROW;
    sheet.scroll(0.0, top);
    drawn();
    sheet.scroll(0.0, top + 3.0);
    assert_eq!(drawn(), (0, 0), "no other record is on the screen");
    sheet.scroll(0.0, top + 3.0 * ROW);
    let (built, _) = drawn();
    assert!((1..=4).contains(&built), "{built} for three records");
}

/// The cells stay mounted, so that a scroll within them allocates next to nothing.
#[test]
fn a_scroll_reuses_its_cells() {
    let mut sheet = counting();
    let nodes = |sheet: &Grid| sheet.surface.store().live_nodes().count();
    for step in 0..40 {
        sheet.scroll(0.0, 1_000.0 + step as f32 * 90.0);
    }
    let before = nodes(&sheet);
    for step in 0..40 {
        sheet.scroll(0.0, 9_000.0 + step as f32 * 90.0);
    }
    assert!(nodes(&sheet).abs_diff(before) < before / 10, "{} nodes, then {}", before, nodes(&sheet));

    let y = 20_000.0;
    sheet.scroll(0.0, y);
    let ((), still) = measure_allocs(|| sheet.scroll(0.0, y + 2.0));
    let ((), lines) = measure_allocs(|| sheet.scroll(0.0, y + 2.0 + 5.0 * ROW));
    assert!(still.allocs < 20, "{still:?}");
    // The content of the cells that come into sight is new: 15 of them, plus those beyond the edge.
    // A dev build with `origins` also notes for each new node where in the source it comes from.
    let limit = if cfg!(feature = "origins") { 1_200 } else { 500 };
    assert!(lines.allocs < limit, "{lines:?}");
}
