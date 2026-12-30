//! Several options or records in one line: as many as there is room for, and how many more there are.

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_query::EntityValue;
use nativeview_reactive::{LocalSignal, Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, TextAlign, WhiteSpace};
use nativeview_view::{AriaProps, ForKeyed, IntoAnyView, KeyedRemount, Node, Show, Text, View};

use super::text::id_of;
use super::value::{entry, one, option_height, read};
use crate::components::collection::{CellContext, CollectionFrame};
use crate::theme::{Theme, use_theme};

/// Room between two of them.
const GAP: f32 = 4.0;
/// Layouts round to pixels.
const ROUNDING: f32 = 1.0;

/// The id of an option or of a record.
#[derive(Clone, PartialEq)]
struct Key(EntityValue);

impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        id_of(&self.0).hash(state);
    }
}

/// How large something is.
#[derive(Clone, Copy, PartialEq)]
struct Size {
    width: f32,
    height: f32,
}

/// How wide the line is, and what is in it.
#[derive(Clone, Default)]
struct Room {
    line: f32,
    sizes: Vec<(Key, Size)>,
}

impl Room {
    fn size(&self, key: &Key) -> Option<Size> {
        self.sizes.iter().find(|(known, _)| known == key).map(|(_, size)| *size)
    }

    /// How large one of them is without the number, if it is `size` now and must not be wider than `most`.
    fn whole(&self, key: &Key, size: Size, most: Option<f32>) -> Size {
        // One that is as wide as it may be wants to be wider. How much, is what was seen before.
        let is_cut = most.is_some_and(|most| size.width + ROUNDING >= most);
        let before = self.size(key).filter(|_| is_cut).map_or(0.0, |known| known.width);
        Size { width: size.width.max(before), ..size }
    }

    /// Notes how large one of them is.
    fn measure(&mut self, key: &Key, size: Size) {
        match self.sizes.iter_mut().find(|(known, _)| known == key) {
            Some((_, known)) => *known = size,
            None => self.sizes.push((key.clone(), size)),
        }
    }
}

/// How many of these widths fit into a line, if there has to be room for a number whenever some do not. At least one is
/// shown. While the layout has not said how wide everything is, it is none.
fn fitting(line: f32, widths: impl Iterator<Item = Option<f32>>, number: f32) -> Option<usize> {
    let line = Some(line).filter(|line| *line > 0.0)? + ROUNDING;
    let (mut end, mut all, mut before) = (0.0, 0, 1);
    for width in widths {
        end += width? + if all > 0 { GAP } else { 0.0 };
        all += 1;
        if end + GAP + number <= line {
            before = all;
        }
    }
    Some(if end <= line { all } else { before })
}

/// About how much room `+12` needs.
fn number_width(theme: &Theme, most: usize) -> f32 {
    let digits = most.checked_ilog10().unwrap_or(0) + 1;
    theme.typography.caption.size * 0.65 * (digits + 1) as f32
}

/// All options or records of a cell. Most cells have one or none, and those measure nothing.
pub(super) fn several(frame: CollectionFrame, cell: CellContext) -> impl View {
    let keys = Memo::new({
        let cell = cell.clone();
        move || {
            read(&cell, |value| {
                let mut all: Vec<Key> = Vec::new();
                for id in cell.field.kind.ids(value) {
                    // One that is in the list twice counts once, as everywhere.
                    if !all.iter().any(|Key(known)| known == id) {
                        all.push(Key(id.clone()));
                    }
                }
                all
            })
        }
    });
    let is_line = Memo::new(move || keys.with(|keys| keys.len() > 1));
    KeyedRemount::new(move || is_line.get(), move |is_line: &bool| {
        if *is_line && frame.has_long_texts() {
            lines(frame, &cell, keys).into_any_view()
        } else if *is_line {
            line(frame, &cell, keys).into_any_view()
        } else {
            one(frame, cell.clone()).into_any_view()
        }
    })
}

/// All of them, in as many lines as they take.
fn lines(frame: CollectionFrame, cell: &CellContext, keys: Memo<Vec<Key>>) -> impl View + use<> {
    let field = Rc::clone(&cell.field);
    let style = || TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(GAP);
    Node::new()
        .style(move || style().min_width_px(0.0))
        .child(ForKeyed::new(move || keys.get(), move |key| entry(frame, &field, &key.0)))
}

/// They stand in a line that wraps, and only the first row of it can be seen. So no layout ever cuts one in the middle.
fn line(frame: CollectionFrame, cell: &CellContext, keys: Memo<Vec<Key>>) -> impl View + use<> {
    let (field, is_end_aligned) = (Rc::clone(&cell.field), cell.is_end_aligned);
    let room = LocalSignal::new(Room::default());
    let number = Memo::new(move || number_width(&use_theme(), keys.with(Vec::len)));
    let shown = Memo::new(move || {
        let number = number.get();
        keys.with(|keys| {
            room.with(|room| {
                let widths = keys.iter().map(|key| room.size(key).map(|size| size.width));
                fitting(room.line, widths, number)
            })
        })
    });
    // At the end of a cell, those that can be seen go there. One that is hidden can be in the same row and take room in it.
    let shift = Memo::new(move || {
        let shown = shown.get().filter(|shown| is_end_aligned && *shown < keys.with(Vec::len))?;
        let used = |room: &Room| {
            let widths = keys.with(|keys| keys.iter().take(shown).filter_map(|key| room.size(key)).map(|size| size.width).sum::<f32>());
            widths + GAP * shown as f32 + number.get()
        };
        Some(room.with(|room| room.line - used(room)).max(0.0))
    });
    // How wide the first one can be, if it is the only one that can be seen. The others are there because there is room.
    let most = move || {
        let is_alone = shown.get() == Some(1) && keys.with(Vec::len) > 1;
        is_alone.then(|| (room.with(|room| room.line) - GAP - number.get()).max(0.0))
    };
    // As high as one of them alone. For a record, that depends on the font.
    let height = Memo::new(move || {
        let highest = keys.with(|keys| {
            room.with(|room| keys.iter().filter_map(|key| room.size(key)).map(|size| size.height).reduce(f32::max))
        });
        highest.filter(|height| *height > 0.0).unwrap_or_else(|| option_height(&use_theme()))
    });
    Node::new()
        .style(move || {
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(if is_end_aligned && shift.get().is_none() { FlexJustify::FlexEnd } else { FlexJustify::FlexStart })
                .gap(GAP)
                .flex_grow(1.0)
                .min_width_px(0.0)
                .height_px(height.get())
                .overflow_clip()
        })
        .on_resize(move |cx| {
            let width = cx.event().width();
            if untrack(|| room.with(|room| room.line)) != width {
                room.with_mut(|room| room.line = width);
            }
        })
        .child(ForKeyed::new(move || keys.get(), move |key| {
            let at = Memo::new({
                let key = key.clone();
                move || keys.with(|keys| keys.iter().position(|known| *known == key)).unwrap_or(0)
            });
            // How many come after this one that cannot be seen, if it is the last one that can.
            let more = Memo::new(move || {
                let hidden = keys.with(Vec::len) - shown.get()?;
                (hidden > 0 && Some(at.get() + 1) == shown.get()).then_some(hidden)
            });
            let is_hidden = Memo::new(move || shown.get().is_some_and(|shown| at.get() >= shown));
            let view = entry(frame, &field, &key.0);
            Node::new()
                .style(move || {
                    // A line that is as wide as what is in it wants the same width with the number as without. So the number
                    // takes its room from the one before it, and moving one takes none either. Only the first one has that
                    // room beside it, and the second one takes it back: so the least width of the line, which is that of one
                    // of them, has room for the first one and the number.
                    let (number, at) = (GAP + number.get(), at.get());
                    let before = if at == 1 { -number } else { 0.0 };
                    let after = if at == 0 { number } else { 0.0 } - if more.get().is_some() { number } else { 0.0 };
                    let shift = shift.get().unwrap_or(0.0);
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(GAP)
                        .margin_inline_start(shift + before)
                        .margin_inline_end(after - shift)
                        .height_px(height.get())
                        .min_width_px(0.0)
                        .max_width_pct(100.0)
                        .opacity(if is_hidden.get() { 0.0 } else { 1.0 })
                })
                .child(
                    Node::new()
                        .style(|| TypedStyle::new().flex_row().align_items(FlexAlign::Center).min_width_px(0.0))
                        .on_resize(move |cx| {
                            let size = Size { width: cx.event().width(), height: cx.event().height() };
                            let most = untrack(|| most().filter(|_| at.get() == 0));
                            let size = untrack(|| room.with(|room| room.whole(&key, size, most)));
                            if untrack(|| room.with(|room| room.size(&key))) != Some(size) {
                                room.with_mut(|room| room.measure(&key, size));
                            }
                        })
                        .child(view),
                )
                .child(Show::new(move || more.get().is_some(), move || {
                    Text(move || format!("+{}", more.get().unwrap_or(0)))
                        // Screen readers read the ones that cannot be seen.
                        .aria(AriaProps::new().hidden(true))
                        .style(move || {
                            let theme = use_theme();
                            // Its room is about right, and in some fonts too small by a part of a pixel. It says nothing
                            // with dots, so it is not limited to a line.
                            let style = TypedStyle::new().width_px(number.get()).flex_shrink(0.0).tabular_nums();
                            let style = style.white_space(WhiteSpace::NoWrap);
                            let style = if is_end_aligned { style.text_align(TextAlign::End) } else { style };
                            style.color(theme.text.secondary).font_size(theme.typography.caption.size).font_weight(500)
                        })
                }))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_are_shown_as_there_is_room_for() {
        let shown = |line: f32, widths: &[f32]| fitting(line, widths.iter().copied().map(Some), 14.0);
        assert_eq!(shown(200.0, &[60.0, 60.0, 60.0]), Some(3));
        assert_eq!(shown(188.0, &[60.0, 60.0, 60.0]), Some(3), "exactly");
        // With a third one hidden, the number has to fit as well.
        assert_eq!(shown(180.0, &[60.0, 60.0, 60.0]), Some(2));
        assert_eq!(shown(142.0, &[60.0, 60.0, 60.0]), Some(2));
        assert_eq!(shown(139.0, &[60.0, 60.0, 60.0]), Some(1));
        // One is always there, however little room it has.
        assert_eq!(shown(30.0, &[60.0, 60.0, 60.0]), Some(1));
        assert_eq!(shown(30.0, &[60.0]), Some(1));
        // A small one after a large one does not jump the queue.
        assert_eq!(shown(100.0, &[60.0, 90.0, 5.0]), Some(1));
    }

    #[test]
    fn a_tag_that_is_cut_is_remembered_as_wide_as_it_was() {
        let (key, size) = (Key(EntityValue::Text("a".into())), |width: f32| Size { width, height: 20.0 });
        let mut room = Room::default();
        let mut see = |width: f32, most: Option<f32>| {
            let size = room.whole(&key, size(width), most);
            room.measure(&key, size);
            size.width
        };
        assert_eq!(see(190.0, None), 190.0);
        assert_eq!(see(180.0, Some(180.0)), 190.0, "it is cut");
        assert_eq!(see(179.5, Some(180.0)), 190.0, "layouts round");
        assert_eq!(see(120.0, Some(180.0)), 120.0, "it has another name");
        assert_eq!(see(90.0, None), 90.0);
        assert_eq!(see(100.0, Some(100.0)), 100.0, "a longer one");
    }

    #[test]
    fn nothing_is_hidden_before_everything_is_measured() {
        assert_eq!(fitting(0.0, [Some(60.0)].into_iter(), 14.0), None);
        assert_eq!(fitting(100.0, [Some(60.0), None].into_iter(), 14.0), None);
    }
}
