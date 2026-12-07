#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "clipboard")]
pub mod ffi {
    /// Well-known clipboard representation format.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum ClipboardFormat {
        PlainText = 1,
        Html = 2,
        Rtf = 3,
        ImagePng = 4,
        FileList = 5,
    }

    /// Multi-format rich clipboard payload (plain UTF-8 text + optional HTML and RTF).
    ///
    /// Supplying multiple representations writes all of them simultaneously to the OS clipboard so
    /// rich editors paste formatted HTML/RTF while plain-text targets paste `plain_text`.
    #[nv_hybrid_struct]
    pub struct RichClipboardPayload {
        pub plain_text: Option<String>,
        pub html: Option<String>,
        pub rtf: Option<String>,
    }

    /// OS clipboard host capability (`interface_id = 0x0010`).
    #[nv_hybrid_module(
        name = "Clipboard",
        binding = "direct",
        impl = "host",
        interface_id = 0x0010,
        contract = "crate::ClipboardRules"
    )]
    pub trait ClipboardSpec {
        /// Reads the current UTF-8 text from the system clipboard (`Ok(None)` when empty).
        fn read_text(&self) -> Result<Option<String>, NvModStatus>;
        /// Writes UTF-8 text into the system clipboard.
        fn write_text(&self, text: String) -> Result<(), NvModStatus>;
        /// Returns whether the system clipboard currently holds non-empty text.
        fn has_text(&self) -> Result<bool, NvModStatus>;
        /// Clears the system clipboard contents.
        fn clear(&self) -> Result<(), NvModStatus>;
        /// Asynchronously reads UTF-8 text from the system clipboard (`Ok(None)` when empty).
        /// Native sync hosts complete inline via `on_done`; browsers bridge `navigator.clipboard.readText()`.
        async fn read_text_async(&self) -> Result<Option<String>, NvModStatus>;
        /// Asynchronously writes UTF-8 text into the system clipboard.
        /// Native sync hosts complete inline via `on_done`; browsers bridge `navigator.clipboard.writeText()`.
        async fn write_text_async(&self, text: String) -> Result<(), NvModStatus>;
        /// Reads available rich representations (`plain_text`, `html`, `rtf`) from the system
        /// clipboard (`Ok(None)` when no supported representation is present).
        fn read_rich(&self) -> Result<Option<RichClipboardPayload>, NvModStatus>;
        /// Writes multiple representations (`plain_text`, `html`, `rtf`) simultaneously into the
        /// system clipboard.
        fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), NvModStatus>;
        /// Returns whether the system clipboard currently advertises the requested format.
        fn has_format(&self, format: ClipboardFormat) -> Result<bool, NvModStatus>;
        /// Asynchronously reads available rich representations (`plain_text`, `html`, `rtf`).
        async fn read_rich_async(&self) -> Result<Option<RichClipboardPayload>, NvModStatus>;
        /// Asynchronously writes multiple rich representations simultaneously.
        async fn write_rich_async(&self, payload: RichClipboardPayload) -> Result<(), NvModStatus>;
        /// Reads raw PNG image bytes from the system clipboard (`Ok(None)` when absent).
        fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus>;
        /// Writes raw PNG image bytes into the system clipboard.
        fn write_image_png(&self, png: Vec<u8>) -> Result<(), NvModStatus>;
        /// Asynchronously reads raw PNG image bytes from the system clipboard (`Ok(None)` when absent).
        async fn read_image_png_async(&self) -> Result<Option<Vec<u8>>, NvModStatus>;
        /// Asynchronously writes raw PNG image bytes into the system clipboard.
        async fn write_image_png_async(&self, png: Vec<u8>) -> Result<(), NvModStatus>;
        /// Reads copied file paths or `file://` URIs from the system clipboard (`Ok(None)` when absent).
        fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus>;
        /// Writes file paths or `file://` URIs into the system clipboard.
        fn write_files(&self, paths: Vec<String>) -> Result<(), NvModStatus>;
        /// Asynchronously reads copied file paths or `file://` URIs from the system clipboard.
        async fn read_files_async(&self) -> Result<Option<Vec<String>>, NvModStatus>;
        /// Asynchronously writes file paths or `file://` URIs into the system clipboard.
        async fn write_files_async(&self, paths: Vec<String>) -> Result<(), NvModStatus>;
    }
}
pub use ffi::*;
