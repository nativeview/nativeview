//! The table on a screen: where lines run, and what has room.

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::PixelBuffer;
use nativeview_engine::LayoutRect;
use nativeview_view::ChildrenFn;

use super::*;

/// Two physical pixels are one logical pixel.
const SCALE: f32 = 2.0;

struct Shot {
    theme: Theme,
    is_rtl: bool,
    look: CollectionLook,
    size: (u32, u32),
}

impl Default for Shot {
    fn default() -> Self {
        Self { theme: Theme::LIGHT, is_rtl: false, look: CollectionLook::default(), size: (900, 560) }
    }
}

impl Shot {
    fn of(self, spec: ViewSpec) -> Drawn {
        let Self { theme, is_rtl, look, size } = self;
        let spec = ViewSpec { layout: Layout { kind: "table".to_owned(), ..Layout::default() }, ..spec };
        let sheet = Sheet::on(Some(screen(size.0 as f32, size.1 as f32)), deals(), spec, move |table| {
            let view = ChildrenFn::new(move || {
                let view = CollectionView::builder()
                    .table(table)
                    .test_id("deals")
                    .look(look)
                    .on_open(|_: EntityId| {})
                    .build();
                let locale = Locale::new(if is_rtl { "ar" } else { "en-US" });
                TraitScope::new(TraitOverrides::new().with::<Locale>(locale), view)
            });
            ThemeProvider::builder().theme(theme).children(view).build().into_any_view()
        });
        Drawn { sheet: Grid(sheet), theme, size }
    }
}

struct Drawn {
    sheet: Grid,
    theme: Theme,
    size: (u32, u32),
}

impl Drawn {
    fn pixels(&self) -> PixelBuffer {
        let mut pixels = PixelBuffer::new(self.size.0 * SCALE as u32, self.size.1 * SCALE as u32);
        let (screen, store) = (self.screen(), self.sheet.surface.store());
        screen.rasterize_with_store(store, &mut pixels, ColorRgba::WHITE);
        pixels
    }

    /// Where a cell is. Its place from above follows from its line: the layout does not know how far the frozen cells
    /// are moved.
    fn cell(&self, line: usize, column: usize) -> LayoutRect {
        let rect = self.rect(&format!("deals-cell-{line}-{column}"));
        LayoutRect { y: y_of(line) - ROW / 2.0, ..rect }
    }

    /// How thick the line around some cells is: at the left, at the right, above and below.
    fn outline(&self, from: CellAt, to: CellAt) -> [usize; 4] {
        let (first, last) = (self.cell(from.record, from.field), self.cell(to.record, to.field));
        let (left, right) = (first.x.min(last.x), (first.x + first.width).max(last.x + last.width));
        let (top, bottom) = (first.y, last.y + last.height);
        let (color, pixels, size) = (self.theme.border.focus, self.pixels(), self.size.0 as f32);
        // Where no text is, and away from the corners.
        let (x, y) = (left + (right - left) * 0.5, top + 7.0);
        let around = |from: f32| (0..12).map(move |step| from - 3.0 + step as f32 / SCALE);
        let beside = |x: f32| thickness(&pixels, color, around(x).filter(|x| (0.0..size).contains(x)).map(|x| (x, y)));
        let above = |y: f32| thickness(&pixels, color, around(y).map(|y| (x, y)));
        [beside(left), beside(right), above(top), above(bottom)]
    }

    fn rect(&self, id: &str) -> LayoutRect {
        self.screen().layout_of(self.sheet.node(id)).expect("everything on the screen has a place")
    }

    fn screen(&self) -> &SkiaBackend {
        self.sheet.screen.as_ref().expect("the sheet is drawn")
    }
}

/// How thick a line of this colour is that a straight way crosses.
fn thickness(pixels: &PixelBuffer, color: ColorRgba, way: impl Iterator<Item = (f32, f32)>) -> usize {
    let is_line = |(x, y): (f32, f32)| {
        let (r, g, b) = pixels.get_rgb((x * SCALE) as u32, (y * SCALE) as u32).expect("a place in the picture");
        [(r, color.r), (g, color.g), (b, color.b)].iter().all(|(is, wanted)| is.abs_diff(*wanted) < 24)
    };
    way.filter(|at| is_line(*at)).count()
}

/// The outline is one line of two pixels on every side, however the cells around it are drawn.
#[test]
fn the_outline_is_as_thick_on_every_side() {
    for (lines, is_rtl) in
        [(GridLines::Rows, false), (GridLines::All, false), (GridLines::Rows, true), (GridLines::All, true)]
    {
        let look = CollectionLook { lines, ..CollectionLook::default() };
        let mut drawn = Shot { look, is_rtl, ..Shot::default() }.of(seeing(&["title", "stage", "owner", "amount"]));
        for (from, to) in [(at(1, 0), at(3, 0)), (at(1, 1), at(3, 2)), (at(0, 2), at(4, 3))] {
            drawn.sheet.act(|table| {
                table.select(from);
                table.extend(to);
            });
            assert_eq!(drawn.outline(from, to), [4; 4], "{from:?} to {to:?}, {lines:?}, rtl {is_rtl}");
        }
        // The editor has one of its own, which is not drawn on top of that of the selection.
        for cell in [at(2, 0), at(2, 1), at(2, 3)] {
            drawn.sheet.act(|table| {
                table.select(cell);
                table.edit(None);
            });
            assert_eq!(drawn.outline(cell, cell), [4; 4], "the editor of {cell:?}, {lines:?}, rtl {is_rtl}");
            drawn.sheet.act(|table| table.cancel());
        }
    }
}

/// Text can have any size, but a line between two pixels is blurred.
#[test]
fn lines_and_columns_begin_at_whole_pixels() {
    for scale in [0.85, 1.15, 1.3, 1.6, 2.0] {
        let shot = Shot { theme: Theme::LIGHT.with_text_scale(scale), ..Shot::default() };
        let drawn = shot.of(seeing(&["title", "stage", "amount", "closes"]));
        for column in 0..4 {
            let LayoutRect { x, width, height, .. } = drawn.rect(&format!("deals-cell-1-{column}"));
            assert!([x, width, height].iter().all(|size| size.fract() == 0.0), "{x} {width} {height} at {scale}");
        }
    }
}

/// The line below a record runs through all columns, also where the frozen one ends.
#[test]
fn the_line_below_a_record_has_no_gap() {
    for lines in [GridLines::Rows, GridLines::All] {
        let look = CollectionLook { lines, ..CollectionLook::default() };
        let drawn = Shot { look, ..Shot::default() }.of(seeing(&["title", "stage", "amount"]));
        let cell = drawn.cell(1, 0);
        let (y, pixels) = (cell.y + cell.height - 0.5, drawn.pixels());
        let base = pixels.get_rgb(10, (cell.y * SCALE) as u32 + 8).unwrap();
        let gaps: Vec<u32> = (0..1_800).filter(|x| pixels.get_rgb(*x, (y * SCALE) as u32).unwrap() == base).collect();
        assert_eq!((gaps.len(), gaps.first()), (0, None), "{lines:?}");
    }
}

/// A sorted column needs room for its icon, its name, the arrow and the rank.
#[test]
fn the_name_of_a_sorted_column_has_room() {
    let sort = ["amount", "title"].map(|field| Sort { field: field.into(), order: Order::Ascending });
    let drawn = Shot::default().of(ViewSpec { sort: sort.into(), ..seeing(&["title", "amount", "stage"]) });
    let head = drawn.sheet.node("deals-head-1");
    let store = drawn.sheet.surface.store();
    let screen = drawn.sheet.screen.as_ref().unwrap();
    let head_rect = screen.layout_of(head).unwrap();
    let mut below = vec![head];
    let mut is_checked = false;
    while let Some(node) = below.pop() {
        below.extend(store.children(node));
        let rect = screen.layout_of(node).unwrap_or(head_rect);
        assert!(
            rect.x >= head_rect.x && rect.x + rect.width <= head_rect.x + head_rect.width + 0.5,
            "{rect:?} in {head_rect:?}"
        );
        is_checked |=
            store.try_row::<nativeview_tables::tables::TextContent>(node).is_some_and(|text| text.text() == "Amount")
                && rect.width > 40.0;
    }
    assert!(is_checked, "the name is cut off");
}

/// The first column stays where it is while the others scroll, and a line says that something is below it.
#[test]
fn a_line_shows_that_columns_are_hidden() {
    let all = ["title", "stage", "owner", "amount", "closes", "tags"];
    for is_rtl in [false, true] {
        let mut drawn = Shot { is_rtl, size: (560, 420), ..Shot::default() }.of(seeing(&all));
        let edge = |drawn: &Drawn| {
            let (cell, pixels) = (drawn.cell(2, 0), drawn.pixels());
            let x = if is_rtl { cell.x + 0.5 } else { cell.x + cell.width - 0.5 };
            (cell.x, pixels.get_rgb((x * SCALE) as u32, ((cell.y + 6.0) * SCALE) as u32).unwrap())
        };
        let (x, before) = edge(&drawn);
        drawn.sheet.act(|table| table.select(at(0, 5)));
        drawn.sheet.frame();
        assert!(drawn.sheet.has("deals-cell-0-5") && !drawn.sheet.has("deals-cell-0-1"), "it scrolls to the cursor");
        let (still, after) = edge(&drawn);
        assert_eq!(x, still);
        assert_ne!(before, after, "rtl {is_rtl}");
    }
}

/// All of the collection begins at the same side, also what is below the grid.
#[test]
fn the_footer_begins_where_the_table_begins() {
    for is_rtl in [false, true] {
        let drawn = Shot { is_rtl, ..Shot::default() }.of(seeing(&["title", "amount"]));
        let (footer, cell) = (drawn.rect("deals-footer"), drawn.cell(0, 0));
        let count = drawn.rect("deals-count");
        let from_the_side = |x: f32, width: f32| if is_rtl { footer.x + footer.width - x - width } else { x - footer.x };
        assert!(from_the_side(cell.x, cell.width) < 1.0, "rtl {is_rtl}");
        assert!(from_the_side(count.x, count.width) < 20.0, "rtl {is_rtl}: {count:?}");
    }
}
