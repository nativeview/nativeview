//! OS-native printing dialogs, PDF & HTML printing, and pagination controls across Web, Apple
//! (macOS `NSPrintOperation` / iOS `UIPrintInteractionController`), Android (`PrintManager`),
//! Windows (`PrintDlg`), Linux (`xdg-desktop-portal` Print / GTK4 `GtkPrintOperation`), and
//! Skia/headless runtimes.

pub mod memory;
pub mod spec;
pub mod validate;

pub use memory::{MemoryPrint, PrintJobKind, RecordedPrintJob};
pub use spec::*;
pub use validate::{
    format_css_page_rule, parse_page_ranges, resolve_paper_dimensions_pt, validate_html,
    validate_margins, validate_options, validate_pdf_bytes, PageRange, MAX_COPIES, MAX_HTML_BYTES,
    MAX_MARGIN_PT, MAX_PAGE_PT, MAX_PDF_BYTES, MIN_PAGE_PT,
};

impl PageMargins {
    /// Uniform `54 pt` (0.75 in) margins on all four sides.
    pub const DEFAULT: Self = Self::uniform(54.0);

    /// Uniform margins of `pts` on all four sides.
    #[inline]
    pub const fn uniform(pts: f64) -> Self {
        Self {
            top_pt: pts,
            right_pt: pts,
            bottom_pt: pts,
            left_pt: pts,
        }
    }
}

impl PrintOptions {
    /// Creates portrait A4 print options with default 54 pt margins, color output, and 1 copy.
    pub fn new(job_name: impl Into<String>) -> Self {
        Self {
            job_name: job_name.into(),
            paper_size: PaperSize::A4,
            custom_width_pt: 595.28,
            custom_height_pt: 841.89,
            orientation: Orientation::Portrait,
            color_mode: ColorMode::Color,
            duplex: DuplexMode::None,
            margins: PageMargins::DEFAULT,
            copies: 1,
            print_backgrounds: true,
            page_ranges: String::new(),
        }
    }

    /// Sets the paper size preset.
    pub fn paper_size(mut self, paper_size: PaperSize) -> Self {
        self.paper_size = paper_size;
        self
    }

    /// Sets custom page dimensions in typographic points (`72 pt/in`).
    pub fn custom_size_pt(mut self, width_pt: f64, height_pt: f64) -> Self {
        self.paper_size = PaperSize::Custom;
        self.custom_width_pt = width_pt;
        self.custom_height_pt = height_pt;
        self
    }

    /// Sets page orientation.
    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Sets color vs monochrome output mode.
    pub fn color_mode(mut self, color_mode: ColorMode) -> Self {
        self.color_mode = color_mode;
        self
    }

    /// Sets duplex printing mode.
    pub fn duplex(mut self, duplex: DuplexMode) -> Self {
        self.duplex = duplex;
        self
    }

    /// Sets page margins in points.
    pub fn margins(mut self, margins: PageMargins) -> Self {
        self.margins = margins;
        self
    }

    /// Sets copy count (`>= 1`).
    pub fn copies(mut self, copies: u32) -> Self {
        self.copies = copies;
        self
    }

    /// Enables or disables background graphics printing (`print-color-adjust`).
    pub fn print_backgrounds(mut self, enabled: bool) -> Self {
        self.print_backgrounds = enabled;
        self
    }

    /// Sets a 1-based page range string such as `"1-3,5"`.
    pub fn page_ranges(mut self, ranges: impl Into<String>) -> Self {
        self.page_ranges = ranges.into();
        self
    }
}
