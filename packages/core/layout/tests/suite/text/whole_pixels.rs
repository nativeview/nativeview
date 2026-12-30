//! Boxes are snapped to whole physical pixels after layout. That may move a box, but it must
//! not take away room its text was given: text that fits is painted whole at every screen scale
//! and at every position, and a box that is a whole number of pixels wide stays that wide.

use std::num::NonZeroU16;
use std::sync::Arc;

use nativeview_abi::NvTextParagraphView;
use nativeview_engine::Viewport;
use nativeview_layout::{HeuristicTextMeasurer, LaidOutScene, TaffyStoreLayout, TextMeasurer, TextStyle, paragraph_text_str};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Display, FlexDirection, JustifyContent, Layout, TextContent, TextOverflow, Typography, WhiteSpace};

/// Scales of real screens: desktops, browsers zoomed in, phones.
const SCALES: [f32; 9] = [1.0, 1.25, 1.5, 2.0, 2.25, 2.625, 2.75, 3.0, 3.5];

/// Measures like a phone does: a text takes a whole number of physical pixels.
struct WholePixels(f32);

impl WholePixels {
    fn up(&self, (width, height): (f32, f32)) -> (f32, f32) {
        ((f64::from(width) * f64::from(self.0)).ceil() as f32 / self.0, height)
    }
}

impl TextMeasurer for WholePixels {
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        self.up(HeuristicTextMeasurer.measure(text, style, max_width))
    }

    fn measure_paragraph(&self, p: &NvTextParagraphView, max_width: Option<f32>) -> (f32, f32) {
        self.up(HeuristicTextMeasurer.measure_paragraph(p, max_width))
    }
}

/// A row `room` wide with `before` empty points in front of one `text`.
struct Row<'a> {
    scale: f32,
    before: f32,
    room: f32,
    justify: JustifyContent,
    text: &'a str,
    size: f32,
    lines: u16,
    /// The width set on the text itself; its own width if absent.
    width: Option<f32>,
}

impl Default for Row<'_> {
    fn default() -> Self {
        Self {
            scale: 1.0, before: 0.0, room: 400.0, justify: JustifyContent::FlexStart, text: "Large", size: 12.0, lines: 1, width: None,
        }
    }
}

impl Row<'_> {
    /// The painted text and the width of its box in physical pixels.
    fn painted(&self, measurer: Arc<dyn TextMeasurer>) -> (String, f64) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let row = tx.create();
        let text = tx.create();
        tx.set_children(NodeId::ROOT, &[row]);
        tx.set_children(row, &[text]);
        tx.edit::<Layout>(row)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .justify_content(self.justify)
            .width(Length::points(self.room))
            .padding_left(Length::points(self.before));
        tx.edit::<TextContent>(text).text(self.text);
        tx.edit::<Typography>(text)
            .font_size(self.size)
            .max_lines(NonZeroU16::new(self.lines))
            .white_space(if self.lines == 1 { WhiteSpace::NoWrap } else { WhiteSpace::Normal })
            .text_overflow(TextOverflow::Ellipsis);
        if let Some(width) = self.width {
            tx.edit::<Layout>(text).width(Length::points(width));
        }
        tx.commit_into(&mut changes);
        let mut scene = LaidOutScene::with_text_measurer(TaffyStoreLayout::new(), measurer);
        scene.set_viewport(Viewport { width: self.room, height: 400.0, scale_factor: self.scale });
        scene.commit_frame(&store, &changes);
        let view = scene.paragraphs().expect("paragraphs").paragraph_view(&store, text).expect("view");
        let rect = scene.layout_of(text).expect("laid out");
        (paragraph_text_str(&view).to_owned(), f64::from(rect.width) * f64::from(self.scale))
    }
}

/// Every position a row of tags can start at, in quarters of a point.
fn positions() -> impl Iterator<Item = f32> {
    (0..=160u16).map(|quarter| f32::from(quarter) * 0.25)
}

/// Whole physical pixels `text` needs, as [`WholePixels`] measures it.
fn needed(text: &str, size: f32, scale: f32) -> f64 {
    let style = TextStyle { font_size: size, ..TextStyle::default() };
    (f64::from(WholePixels(scale).measure(text, &style, None).0) * f64::from(scale)).round()
}

#[test]
fn a_text_measured_in_whole_pixels_is_never_cut_and_its_box_keeps_them() {
    let mut wrong = Vec::new();
    for scale in SCALES {
        for before in positions() {
            for size in [11.0, 12.0, 13.0, 14.0] {
                for justify in [JustifyContent::FlexStart, JustifyContent::Center, JustifyContent::FlexEnd] {
                    // 1080 physical pixels, like many phones.
                    let row = Row { scale, before, room: 1080.0 / scale, justify, size, ..Row::default() };
                    let (painted, pixels) = row.painted(Arc::new(WholePixels(scale)));
                    let needed = needed(row.text, size, scale);
                    if painted != row.text || pixels < needed - 0.01 {
                        wrong.push(format!("{painted:?} in {pixels:.2} of {needed} px, scale {scale}, {before} pt in, {size} pt, {justify:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} texts lost room they had, such as:\n{}", wrong.len(), wrong[..wrong.len().min(12)].join("\n"));
}

/// Desktops measure in fractions of a pixel. The box may then be snapped narrower than the text;
/// nothing is cut for that.
#[test]
fn a_text_measured_in_fractions_of_a_pixel_is_never_cut() {
    let mut wrong = Vec::new();
    for scale in SCALES {
        for before in positions() {
            for (text, lines) in [("Large", 1), ("Enterprise", 1), ("Add deal", 2)] {
                for size in [11.0, 13.0] {
                    let (painted, _) = Row { scale, before, text, size, lines, ..Row::default() }.painted(Arc::new(HeuristicTextMeasurer));
                    if painted != text {
                        wrong.push(format!("{painted:?}, scale {scale}, {before} pt in, {size} pt"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} texts were cut, such as:\n{}", wrong.len(), wrong[..wrong.len().min(12)].join("\n"));
}

#[test]
fn a_text_with_less_room_than_it_needs_is_still_cut() {
    for scale in SCALES {
        for before in positions() {
            for missing in [0.1, 0.5, 4.0] {
                let needed = needed("Large", 12.0, scale) as f32 / scale;
                let row = Row { scale, before, width: Some(needed - missing), ..Row::default() };
                let (painted, _) = row.painted(Arc::new(WholePixels(scale)));
                assert!(painted.ends_with('…'), "{painted:?} with {missing} pt too little, scale {scale}, {before} pt in");
            }
        }
    }
}

/// The room left of a text in a full row is what the row has left, to the fraction of a pixel.
#[test]
fn a_text_that_fills_its_row_exactly_is_painted_whole() {
    for scale in SCALES {
        for before in positions() {
            for text in ["Large", "Enterprise"] {
                let room = before + needed(text, 12.0, scale) as f32 / scale;
                let (painted, _) = Row { scale, before, room, text, ..Row::default() }.painted(Arc::new(WholePixels(scale)));
                assert_eq!(painted, text, "scale {scale}, {before} pt in");
            }
        }
    }
}
