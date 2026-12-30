//! Core types for pure-Rust document pagination, print preview, and vector PDF 1.4 export
//! ([`PageSpec`], [`PageMargins`], [`PdfFont`], [`PageTextAlign`], [`DocumentBlock`],
//! [`DocumentSpec`], [`PagePrimitive`], [`PaginatedPage`], [`PaginatedDocument`]).

use nativeview_abi::ColorRgba;

use super::pdf::PdfImage;

/// Returns `v` when finite and strictly positive, otherwise `fallback`.
#[inline]
pub fn finite_pos(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        fallback
    }
}

/// Returns `v` when finite and non-negative, otherwise `fallback`.
#[inline]
pub fn finite_non_neg(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v >= 0.0 {
        v
    } else {
        fallback
    }
}

/// Page margin insets in typographic points (`1 in = 72 pt`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageMargins {
    /// Top margin in points.
    pub top: f32,
    /// Right margin in points.
    pub right: f32,
    /// Bottom margin in points.
    pub bottom: f32,
    /// Left margin in points.
    pub left: f32,
}

impl PageMargins {
    /// Uniform `54 pt` (0.75 in) margins on all four sides.
    pub const DEFAULT: Self = Self::uniform(54.0);
    /// Uniform `72 pt` (1.0 in) margins on all four sides.
    pub const WIDE: Self = Self::uniform(72.0);
    /// Uniform `36 pt` (0.5 in) margins on all four sides.
    pub const NARROW: Self = Self::uniform(36.0);

    /// Creates uniform margins of `pts` on all four sides.
    #[inline]
    pub const fn uniform(pts: f32) -> Self {
        Self {
            top: pts,
            right: pts,
            bottom: pts,
            left: pts,
        }
    }

    /// Creates margins with explicit `(top, right, bottom, left)` point insets.
    #[inline]
    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }
}

impl Default for PageMargins {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Maximum page size in default PDF user space (200 inches).
pub(crate) const MAX_PAGE_PT: f32 = 14_400.0;
pub(crate) const MAX_FONT_PT: f32 = 1_000.0;

pub(crate) fn page_size(width: f32, height: f32) -> (f32, f32) {
    (
        finite_pos(width, PageSpec::A4.width_pt).clamp(72., MAX_PAGE_PT),
        finite_pos(height, PageSpec::A4.height_pt).clamp(72., MAX_PAGE_PT),
    )
}

/// Physical page dimensions, margin bands, and widow/orphan typography rules (in points, `72 pt/in`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSpec {
    /// Page width in typographic points.
    pub width_pt: f32,
    /// Page height in typographic points.
    pub height_pt: f32,
    /// Outer margins in points.
    pub margins: PageMargins,
    /// Reserved top running-header band inside the top margin (`0.0` disables band offset).
    pub header_height_pt: f32,
    /// Reserved bottom running-footer band inside the bottom margin (`0.0` disables band offset).
    pub footer_height_pt: f32,
    /// Minimum lines of a split paragraph kept together at the top of the next page (default `2`).
    pub widows: u8,
    /// Minimum lines of a split paragraph kept together at the bottom of the current page (default `2`).
    pub orphans: u8,
}

impl PageSpec {
    /// ISO 216 A4 portrait (`595.28 × 841.89 pt`).
    pub const A4: Self = Self::custom(595.28, 841.89);
    /// US Letter portrait (`612 × 792 pt`).
    pub const LETTER: Self = Self::custom(612.0, 792.0);
    /// US Legal portrait (`612 × 1008 pt`).
    pub const LEGAL: Self = Self::custom(612.0, 1008.0);
    /// ISO 216 A5 portrait (`419.53 × 595.28 pt`).
    pub const A5: Self = Self::custom(419.53, 595.28);

    /// Creates a custom page box `(width_pt, height_pt)` with default margins and 2-line widow/orphan rules.
    #[inline]
    pub const fn custom(width_pt: f32, height_pt: f32) -> Self {
        Self {
            width_pt,
            height_pt,
            margins: PageMargins::DEFAULT,
            header_height_pt: 20.0,
            footer_height_pt: 20.0,
            widows: 2,
            orphans: 2,
        }
    }

    /// Swaps `width_pt` and `height_pt` for landscape orientation.
    #[inline]
    pub const fn landscape(self) -> Self {
        Self {
            width_pt: self.height_pt,
            height_pt: self.width_pt,
            ..self
        }
    }

    /// Sets explicit page margins.
    #[inline]
    pub const fn with_margins(mut self, margins: PageMargins) -> Self {
        self.margins = margins;
        self
    }

    /// Sets widow and orphan minimum line counts (`>= 1`).
    #[inline]
    pub const fn with_widows_orphans(mut self, widows: u8, orphans: u8) -> Self {
        self.widows = if widows == 0 { 1 } else { widows };
        self.orphans = if orphans == 0 { 1 } else { orphans };
        self
    }

    /// Returns sanitized `(width_pt, height_pt)` guaranteeing finite positive page dimensions.
    #[inline]
    pub fn sanitized_size(&self) -> (f32, f32) {
        page_size(self.width_pt, self.height_pt)
    }

    /// Returns the sanitized usable content rectangle `(x, y, width, height)` in top-left page points.
    #[inline]
    pub fn content_rect(&self) -> (f32, f32, f32, f32) {
        let (pw, ph) = self.sanitized_size();
        let ml = finite_non_neg(self.margins.left, 54.0).min(pw * 0.4);
        let mr = finite_non_neg(self.margins.right, 54.0).min(pw * 0.4);
        let mt = finite_non_neg(self.margins.top, 54.0).min(ph * 0.35);
        let mb = finite_non_neg(self.margins.bottom, 54.0).min(ph * 0.35);
        let hh = finite_non_neg(self.header_height_pt, 0.0).min(ph * 0.15);
        let fh = finite_non_neg(self.footer_height_pt, 0.0).min(ph * 0.15);
        // Preserve the minimum body area by shrinking opposing insets proportionally.
        // Simply extending the body downwards can cover the entire running footer.
        let axis = |extent: f32, before: f32, after: f32| {
            let available = extent - 36.0;
            let reserved = before + after;
            if reserved > available {
                (before * (available / reserved), 36.0)
            } else {
                (before, extent - reserved)
            }
        };
        let (x, w) = axis(pw, ml, mr);
        let (y, h) = axis(ph, mt + hh, mb + fh);
        (x, y, w, h)
    }
}

impl Default for PageSpec {
    #[inline]
    fn default() -> Self {
        Self::A4
    }
}

/// Standard PDF Type 1 / cross-platform font role for paginated documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PdfFont {
    /// Proportional sans-serif (`/Helvetica`).
    #[default]
    Sans,
    /// Bold proportional sans-serif (`/Helvetica-Bold`).
    SansBold,
    /// Monospace (`/Courier`).
    Mono,
}

impl PdfFont {
    const ALL: [Self; 3] = [Self::Sans, Self::SansBold, Self::Mono];

    #[inline]
    pub(crate) const fn pdf_resource_name(self) -> &'static str {
        match self {
            Self::Sans => "/F1",
            Self::SansBold => "/F2",
            Self::Mono => "/F3",
        }
    }
}

/// One `T` for every [`PdfFont`].
#[derive(Debug, Clone, Default)]
pub(crate) struct ByFont<T>([T; 3]);

impl<T> ByFont<T> {
    pub(crate) fn new(make: impl FnMut(PdfFont) -> T) -> Self {
        Self(PdfFont::ALL.map(make))
    }

    pub(crate) fn get(&self, font: PdfFont) -> &T {
        &self.0[font as usize]
    }

    pub(crate) fn get_mut(&mut self, font: PdfFont) -> &mut T {
        &mut self.0[font as usize]
    }
}

/// Horizontal text alignment within a positioned text box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PageTextAlign {
    /// Left-aligned text.
    #[default]
    Left,
    /// Centered text.
    Center,
    /// Right-aligned text.
    Right,
}

/// Semantic flow block laid out by [`super::layout::paginate_document`].
#[derive(Debug, Clone, PartialEq)]
pub enum DocumentBlock {
    /// Section heading (`level` in `1..=6`); when `keep_with_next` is `true`, never orphaned at page bottom.
    Heading {
        /// Heading level (`1` = title .. `6` = sub-label).
        level: u8,
        /// Heading text.
        text: String,
        /// Keep heading attached to at least the start of the following block.
        keep_with_next: bool,
    },
    /// Word-wrapped paragraph honoring [`PageSpec::widows`] and [`PageSpec::orphans`].
    Paragraph {
        /// Paragraph text (explicit `\n` breaks preserved).
        text: String,
        /// Font face.
        font: PdfFont,
        /// Font size in points.
        font_size: f32,
        /// Line-height multiplier (`>= 1.0`, default `1.45`).
        line_height: f32,
        /// Text color.
        color: ColorRgba,
        /// Trailing space after paragraph in points.
        space_after: f32,
    },
    /// Horizontal divider rule across the content width.
    Rule {
        /// Stroke thickness in points.
        thickness: f32,
        /// Stroke color.
        color: ColorRgba,
        /// Trailing space in points.
        space_after: f32,
    },
    /// Structured data table supporting automatic multi-page splitting and repeated column headers.
    Table {
        /// Column header labels.
        headers: Vec<String>,
        /// Body rows (each row is a list of cell strings).
        rows: Vec<Vec<String>>,
        /// Relative column widths (empty -> equal widths).
        col_weights: Vec<f32>,
        /// Automatically re-emit the header row at the top of continuation pages.
        repeat_header: bool,
    },
    /// Callout card with left accent bar and soft fill, kept together where a page can hold it.
    Callout {
        /// Callout heading.
        title: String,
        /// Callout body text.
        body: String,
        /// Accent stripe color.
        accent: ColorRgba,
        /// Card background fill color.
        background: ColorRgba,
    },
    /// Embedded raster image (JPEG, PNG, RGB, or RGBA) fitted into the content column.
    Image {
        /// Raster image payload embedded as a PDF Image XObject.
        image: PdfImage,
        /// Optional display width in points, fitted into the content box and, below a heading that
        /// opens the page, into the room the heading leaves.
        width_pt: Option<f32>,
        /// Optional display height in points (`None` preserves the image aspect ratio).
        height_pt: Option<f32>,
        /// Horizontal alignment inside the content column.
        align: PageTextAlign,
        /// Trailing space after the image in points.
        space_after: f32,
    },
    /// Forces a hard break to a new page.
    PageBreak,
}

impl DocumentBlock {
    /// Creates a `keep_with_next = true` heading at `level` (`1..=6`).
    pub fn heading(level: u8, text: impl Into<String>) -> Self {
        Self::Heading {
            level: level.clamp(1, 6),
            text: text.into(),
            keep_with_next: true,
        }
    }

    /// Creates a body paragraph (`10.5 pt` sans, `1.45` line-height, `8 pt` trailing gap).
    pub fn paragraph(text: impl Into<String>) -> Self {
        Self::Paragraph {
            text: text.into(),
            font: PdfFont::Sans,
            font_size: 10.5,
            line_height: 1.45,
            color: crate::Theme::LIGHT.text.primary,
            space_after: 8.0,
        }
    }

    /// Creates a monospace code block paragraph.
    pub fn code_block(text: impl Into<String>) -> Self {
        Self::Paragraph {
            text: text.into(),
            font: PdfFont::Mono,
            font_size: 9.0,
            line_height: 1.4,
            color: crate::Theme::LIGHT.text.secondary,
            space_after: 8.0,
        }
    }

    /// Creates a subtle horizontal divider rule.
    pub fn rule() -> Self {
        Self::Rule {
            thickness: 0.75,
            color: crate::Theme::LIGHT.border.strong,
            space_after: 10.0,
        }
    }

    /// Creates an embedded image block preserving aspect ratio within the content column.
    pub fn image(image: PdfImage, width_pt: Option<f32>, height_pt: Option<f32>) -> Self {
        Self::Image {
            image,
            width_pt,
            height_pt,
            align: PageTextAlign::Left,
            space_after: 10.0,
        }
    }
}

/// Complete high-level document specification fed into [`super::layout::paginate_document`].
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentSpec {
    /// Document title (embedded in PDF `/Info` dictionary).
    pub title: String,
    /// Document author (embedded in PDF `/Info` dictionary).
    pub author: String,
    /// Physical page box, margins, and widow/orphan settings.
    pub page: PageSpec,
    /// Optional running header template supporting `{page}` and `{total}` placeholders.
    pub header_template: Option<String>,
    /// Optional running footer template supporting `{page}` and `{total}` placeholders.
    pub footer_template: Option<String>,
    /// Ordered sequence of flow blocks to paginate.
    pub blocks: Vec<DocumentBlock>,
}

impl DocumentSpec {
    /// Creates an empty [`DocumentSpec`] with `title` and `page`.
    pub fn new(title: impl Into<String>, page: PageSpec) -> Self {
        Self {
            title: title.into(),
            author: String::new(),
            page,
            header_template: None,
            footer_template: None,
            blocks: Vec::new(),
        }
    }

    /// Sets the document author metadata.
    pub fn with_author(mut self, author: impl Into<String>) -> Self {
        self.author = author.into();
        self
    }

    /// Sets the running header template (`{page}` / `{total}` interpolated on every page).
    pub fn with_header(mut self, template: impl Into<String>) -> Self {
        self.header_template = Some(template.into());
        self
    }

    /// Sets the running footer template (`{page}` / `{total}` interpolated on every page).
    pub fn with_footer(mut self, template: impl Into<String>) -> Self {
        self.footer_template = Some(template.into());
        self
    }

    /// Appends a [`DocumentBlock`] in builder style.
    pub fn push(mut self, block: DocumentBlock) -> Self {
        self.blocks.push(block);
        self
    }
}

/// Positioned vector drawing primitive on a [`PaginatedPage`] (top-left origin in points).
#[derive(Debug, Clone, PartialEq)]
pub enum PagePrimitive {
    /// Single laid-out text line.
    Text {
        /// Left box coordinate in points.
        x: f32,
        /// Top coordinate in points.
        y: f32,
        /// Box width in points (used for center/right alignment).
        width: f32,
        /// Font face.
        font: PdfFont,
        /// Font size in points.
        font_size: f32,
        /// Fill color.
        color: ColorRgba,
        /// Horizontal alignment inside `[x, x + width]`.
        align: PageTextAlign,
        /// Line text content.
        text: String,
    },
    /// Axis-aligned rectangle with optional fill and border stroke.
    Rect {
        /// Left coordinate in points.
        x: f32,
        /// Top coordinate in points.
        y: f32,
        /// Width in points.
        width: f32,
        /// Height in points.
        height: f32,
        /// Optional interior fill color.
        fill: Option<ColorRgba>,
        /// Optional border `(color, stroke_width_pt)`.
        stroke: Option<(ColorRgba, f32)>,
    },
    /// Straight vector line segment.
    Line {
        /// Start X in points.
        x1: f32,
        /// Start Y in points.
        y1: f32,
        /// End X in points.
        x2: f32,
        /// End Y in points.
        y2: f32,
        /// Stroke color.
        color: ColorRgba,
        /// Stroke width in points.
        thickness: f32,
    },
    /// Embedded raster image placed at `(x, y, width, height)` in top-left page points.
    Image {
        /// Left coordinate in points.
        x: f32,
        /// Top coordinate in points.
        y: f32,
        /// Drawn width in points.
        width: f32,
        /// Drawn height in points.
        height: f32,
        /// Raster image payload.
        image: PdfImage,
    },
}

/// Single finalized page with exact point dimensions and positioned vector primitives.
#[derive(Debug, Clone, PartialEq)]
pub struct PaginatedPage {
    /// 0-based page index.
    pub index: usize,
    /// Page width in points.
    pub width_pt: f32,
    /// Page height in points.
    pub height_pt: f32,
    /// Ordered draw primitives in top-left page coordinates.
    pub primitives: Vec<PagePrimitive>,
}

/// Output of [`super::layout::paginate_document`], consumable by both [`super::pdf::export_pdf`]
/// and [`super::preview::PrintPreview`].
#[derive(Debug, Clone, PartialEq)]
pub struct PaginatedDocument {
    /// Document title.
    pub title: String,
    /// Document author.
    pub author: String,
    /// Finalized pages (always contains at least 1 page).
    pub pages: Vec<PaginatedPage>,
}
