//! Use cosmic-text's owned ShapeLine boundary so variation selection happens after
//! fallback and BiDi resolution, but before line breaking and visual placement.

use cosmic_text::{Buffer, LayoutLine, LayoutRun, ShapeLine, Shaping, Wrap};
use nativeview_abi::NvTextParagraphView;

use crate::fallback::FontSystemSlot;

struct Line {
    shape: ShapeLine,
    layout: Vec<LayoutLine>,
}

/// Shaped text and its line layout. Width probes reuse the same shaped words.
pub struct ShapedText {
    pub(crate) source: Buffer,
    lines: Vec<Line>,
    shaped: usize,
    laid_out: usize,
}

impl ShapedText {
    pub(crate) fn new(source: Buffer) -> Self {
        Self {
            source,
            lines: Vec::new(),
            shaped: 0,
            laid_out: 0,
        }
    }

    pub(crate) fn plain(source: Buffer, system: &mut FontSystemSlot) -> Self {
        let mut text = Self::new(source);
        text.shape(system, None);
        text
    }

    pub(crate) fn shape(
        &mut self,
        system: &mut FontSystemSlot,
        view: Option<&NvTextParagraphView>,
    ) {
        self.shaped = 0;
        self.layout(system, view);
    }

    pub(crate) fn resize(
        &mut self,
        system: &mut FontSystemSlot,
        view: &NvTextParagraphView,
        width: f32,
        height: Option<f32>,
    ) {
        self.source.set_size(Some(width), height);
        self.layout(system, Some(view));
    }

    fn layout(&mut self, system: &mut FontSystemSlot, view: Option<&NvTextParagraphView>) {
        self.laid_out = 0;
        let source = &self.source;
        let metrics = source.metrics();
        let (width, height) = source.size();
        let mut top = 0.0;
        for (i, input) in source.lines.iter().enumerate() {
            if height.is_some_and(|h| top > h) {
                break;
            }
            if i >= self.shaped {
                let (text, attrs, tabs) = (input.text(), input.attrs_list(), source.tab_width());
                if let Some(line) = self.lines.get_mut(i) {
                    line.shape
                        .build(&mut system.fs, text, attrs, Shaping::Advanced, tabs);
                } else {
                    self.lines.push(Line {
                        shape: ShapeLine::new(&mut system.fs, text, attrs, Shaping::Advanced, tabs),
                        layout: Vec::new(),
                    });
                }
                // cosmic-text appends independently shaped style runs in logical order,
                // then reverses entire words for RTL paragraphs. In a split RTL word this
                // leaves the runs themselves back to front. Preserve mark order within
                // clusters and restore the order expected by the paragraph's pen.
                let shape = &mut self.lines[i].shape;
                if attrs.spans_iter().next().is_some() {
                    let rtl = shape.rtl;
                    for span in shape.spans.iter_mut().filter(|s| s.level.is_rtl()) {
                        for word in &mut span.words {
                            let key = |g: &cosmic_text::ShapeGlyph| if rtl { g.start } else { !g.start };
                            if !word.glyphs.is_sorted_by_key(key) {
                                word.glyphs.sort_by_key(key);
                            }
                        }
                    }
                }
                system.variations.apply(
                    &mut system.fs,
                    shape,
                    input,
                    metrics.font_size,
                    view,
                    source.tab_width(),
                );
                self.shaped += 1;
            }
            let line = &mut self.lines[i];
            // cosmic-text 0.19 layout_spans drops an initial opposite-direction
            // span in no-wrap mode (its end is the zero start cursor). The word
            // path keeps that span and cannot wrap without a width constraint.
            let wrap = if source.wrap() == Wrap::None
                && width.is_none()
                && line
                    .shape
                    .spans
                    .first()
                    .is_some_and(|s| s.level.is_rtl() != line.shape.rtl)
            {
                Wrap::Word
            } else {
                source.wrap()
            };
            line.shape.layout_to_buffer(
                &mut system.variations.layout,
                metrics.font_size,
                width,
                wrap,
                source.ellipsize(),
                input.align(),
                &mut line.layout,
                source.monospace_width(),
                source.hinting(),
            );
            self.laid_out += 1;
            if height.is_some() {
                top += line
                    .layout
                    .iter()
                    .map(|l| l.line_height_opt.unwrap_or(metrics.line_height))
                    .sum::<f32>();
            }
        }
    }

    /// Visible runs in the same logical coordinates as cosmic-text's LayoutRunIter.
    pub fn layout_runs(&self) -> impl Iterator<Item = LayoutRun<'_>> {
        let height = self.source.size().1;
        let default_height = self.source.metrics().line_height;
        self.source
            .lines
            .iter()
            .zip(&self.lines[..self.laid_out])
            .enumerate()
            .flat_map(|(line_i, (input, line))| {
                line.layout
                    .iter()
                    .map(move |l| (line_i, input, line.shape.rtl, l))
            })
            .scan(0.0, move |top, (line_i, input, rtl, l)| {
                let line_height = l.line_height_opt.unwrap_or(default_height);
                let line_top = *top;
                let offset = (line_height - (l.max_ascent + l.max_descent)) * 0.5;
                let line_y = line_top + offset + l.max_ascent;
                if height.is_some_and(|h| line_y - l.max_ascent > h) {
                    return None;
                }
                *top += line_height;
                Some(LayoutRun {
                    line_i,
                    text: input.text(),
                    rtl,
                    glyphs: &l.glyphs,
                    decorations: &l.decorations,
                    line_y,
                    line_top,
                    line_height,
                    line_w: l.w,
                })
            })
    }
}
