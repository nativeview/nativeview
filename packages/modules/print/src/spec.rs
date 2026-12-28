#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "print")]
pub mod ffi {
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum Orientation {
        Portrait = 0,
        Landscape = 1,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum ColorMode {
        Color = 0,
        Monochrome = 1,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum DuplexMode {
        None = 0,
        LongEdge = 1,
        ShortEdge = 2,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PaperSize {
        A4 = 0,
        Letter = 1,
        Legal = 2,
        A5 = 3,
        Custom = 4,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PrintOutcome {
        Completed = 0,
        Cancelled = 1,
        Queued = 2,
    }

    #[nv_hybrid_struct]
    pub struct PageMargins {
        pub top_pt: f64,
        pub right_pt: f64,
        pub bottom_pt: f64,
        pub left_pt: f64,
    }

    #[nv_hybrid_struct]
    pub struct PrintOptions {
        /// Human-readable print job name shown in the OS print queue and PDF Save dialog.
        pub job_name: String,
        pub paper_size: PaperSize,
        /// Custom page width in typographic points (72 pt/in), used when `paper_size == Custom`.
        pub custom_width_pt: f64,
        /// Custom page height in typographic points (72 pt/in), used when `paper_size == Custom`.
        pub custom_height_pt: f64,
        pub orientation: Orientation,
        pub color_mode: ColorMode,
        pub duplex: DuplexMode,
        pub margins: PageMargins,
        /// Requested copy count (`>= 1`).
        pub copies: u32,
        /// Whether to print background colors and images where supported (`print-color-adjust`).
        pub print_backgrounds: bool,
        /// Optional page range specification (e.g. `"1-3,5"`), empty for all pages.
        pub page_ranges: String,
    }

    #[nv_hybrid_struct]
    pub struct PrintCapabilities {
        pub can_print: bool,
        pub supports_pdf: bool,
        pub supports_html: bool,
        pub supports_current_page: bool,
        pub supports_duplex: bool,
        pub supports_color_mode: bool,
    }

    #[nv_hybrid_struct]
    pub struct PrintResult {
        pub outcome: PrintOutcome,
        /// Optional OS print job identifier or target printer display name.
        pub job_id: Option<String>,
    }

    #[nv_hybrid_module(name = "Print", binding = "direct", impl = "host")]
    pub trait PrintSpec {
        /// Reports the printing capabilities available on the active platform host.
        fn capabilities(&self) -> Result<PrintCapabilities, NvModStatus>;
        /// Prints the current active document/view (invoking `window.print()` with `@page` and
        /// `print:` media handling + `beforeprint`/`afterprint` hooks on Web, or printing the
        /// active window view on native hosts).
        async fn print_current(&self, options: PrintOptions) -> Result<PrintResult, NvModStatus>;
        /// Presents the OS-native print dialog for an in-memory PDF document (`%PDF-...`).
        async fn print_pdf(
            &self,
            pdf_bytes: Vec<u8>,
            options: PrintOptions,
        ) -> Result<PrintResult, NvModStatus>;
        /// Presents the OS-native print dialog for an HTML markup document (including mobile
        /// HTML-tab fallback on Web).
        async fn print_html(
            &self,
            html: String,
            options: PrintOptions,
        ) -> Result<PrintResult, NvModStatus>;
        /// Cancels the currently active print dialog or spooled print job, if any.
        fn cancel_active(&self) -> Result<(), NvModStatus>;
    }
}
pub use ffi::*;
