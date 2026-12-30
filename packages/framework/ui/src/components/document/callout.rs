//! Callout cards: kept on one page where a page can hold them, split between lines otherwise, with
//! the background and the accent stripe on every page.

use nativeview_abi::ColorRgba;

use super::layout::{HEADING_COLOR, Paginator, TABLE_BORDER_COLOR};
use super::types::{PagePrimitive, PageTextAlign, PdfFont};

const PAD: f32 = 10.0;
const STRIPE: f32 = 4.0;
const TITLE_LH: f32 = 14.5;
const BODY_LH: f32 = 13.5;
const TITLE_GAP: f32 = 3.0;
const SPACE_AFTER: f32 = 10.0;

struct Line {
    font: PdfFont,
    size: f32,
    height: f32,
    text: String,
}

fn box_height(lines: &[Line]) -> f32 {
    PAD * 2.0 + lines.iter().map(|line| line.height).sum::<f32>()
}

impl Paginator<'_> {
    fn callout_width(&self) -> f32 {
        self.cw - PAD * 2.0 - STRIPE
    }

    /// The title's lines and their count, then the body's.
    fn callout_lines(&self, title: &str, body: &str) -> (Vec<Line>, usize) {
        let mut lines: Vec<Line> = Vec::new();
        let mut titles = 0;
        for (text, font, size, height) in [
            (title, PdfFont::SansBold, 10.5, TITLE_LH),
            (body, PdfFont::Sans, 9.5, BODY_LH),
        ] {
            titles = lines.len();
            if let Some(title) = lines.last_mut() {
                title.height += TITLE_GAP;
            }
            let wrapped = self.wrap(text, font, size, self.callout_width());
            lines.extend(wrapped.into_iter().map(|text| Line {
                font,
                size,
                height,
                text,
            }));
        }
        (lines, titles)
    }

    pub(crate) fn measure_callout_height(&self, title: &str, body: &str) -> f32 {
        box_height(&self.callout_lines(title, body).0)
    }

    pub(crate) fn layout_callout(
        &mut self,
        title: &str,
        body: &str,
        accent: ColorRgba,
        background: ColorRgba,
    ) {
        let (lines, titles) = self.callout_lines(title, body);
        // Where a page can hold the card, it moves there whole, unless that strands its heading.
        let whole = box_height(&lines);
        if whole <= self.ch + 1e-3 && !self.fits(whole) && self.may_move() {
            self.new_page();
        }
        let mut rest = lines.as_slice();
        // A split card keeps its title with the first line of its body.
        let mut lead = if self.heads_page { 1 } else { titles + 1 };
        while !rest.is_empty() {
            if !self.fits(box_height(&rest[..lead.min(rest.len())])) && self.page_has_content() {
                self.new_page();
            }
            lead = 1;
            let mut height = PAD * 2.0;
            let fitting = rest
                .iter()
                .take_while(|line| {
                    height += line.height;
                    self.fits(height)
                })
                .count()
                .max(1);
            let left = rest.len() - fitting;
            let pull = usize::from(self.spec.widows).saturating_sub(left);
            let take = if left > 0 && fitting > pull + 1 {
                fitting - pull
            } else {
                fitting
            };
            let (slice, tail) = rest.split_at(take);
            self.emit_callout(slice, accent, background);
            rest = tail;
            if !rest.is_empty() {
                self.new_page();
            }
        }
        self.cursor_y += SPACE_AFTER;
    }

    fn emit_callout(&mut self, lines: &[Line], accent: ColorRgba, background: ColorRgba) {
        let (top, height) = (self.cursor_y, box_height(lines));
        self.push_prim(PagePrimitive::Rect {
            x: self.cx,
            y: top,
            width: self.cw,
            height,
            fill: Some(background),
            stroke: Some((TABLE_BORDER_COLOR, 0.5)),
        });
        self.push_prim(PagePrimitive::Rect {
            x: self.cx,
            y: top,
            width: 3.5,
            height,
            fill: Some(accent),
            stroke: None,
        });
        let mut y = top + PAD;
        for line in lines {
            self.push_prim(PagePrimitive::Text {
                x: self.cx + PAD + STRIPE,
                y,
                width: self.callout_width(),
                font: line.font,
                font_size: line.size,
                color: HEADING_COLOR,
                align: PageTextAlign::Left,
                text: line.text.clone(),
            });
            y += line.height;
        }
        self.cursor_y = top + height;
    }
}
