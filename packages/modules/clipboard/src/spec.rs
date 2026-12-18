#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "clipboard")]
pub mod ffi {
    /// Well-known clipboard representation format.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum ClipboardFormat {
        /// Plain UTF-8 text, e.g. `"hello"`.
        PlainText = 1,
        /// HTML markup, e.g. `"<b>hello</b>"`.
        Html = 2,
        /// Rich Text Format document, e.g. `"{\\rtf1 hello}"`.
        Rtf = 3,
        /// A PNG-encoded image (bytes starting with the PNG signature).
        ImagePng = 4,
        /// A list of copied files, as paths or `file://` URIs.
        FileList = 5,
    }

    /// Clipboard content in several text formats at once (plain text, HTML, RTF).
    ///
    /// Supplying multiple representations writes all of them simultaneously to the OS clipboard so
    /// rich-text editors paste the formatted HTML or RTF while plain-text targets paste the plain
    /// text representation.
    #[nv_hybrid_struct]
    pub struct RichClipboardPayload {
        /// Plain-text representation, e.g. `"hello"`. Omitted when no plain text is provided or present.
        pub plain_text: Option<String>,
        /// HTML representation, e.g. `"<b>hello</b>"`. Omitted when no HTML is provided or present.
        pub html: Option<String>,
        /// RTF representation, e.g. `"{\\rtf1 hello}"`. Omitted when no RTF is provided or present.
        pub rtf: Option<String>,
    }

    /// Read and write the system clipboard: text, rich text, PNG images and file lists.
    #[nv_hybrid_module(
        name = "Clipboard",
        binding = "direct",
        impl = "host",
        interface_id = 0x0010,
        contract = "crate::ClipboardRules"
    )]
    pub trait ClipboardSpec {
        /// Reads the current UTF-8 text from the system clipboard (returns empty when no text is present).
        fn read_text(&self) -> Result<Option<String>, NvModStatus>;
        /// Writes UTF-8 text into the system clipboard.
        fn write_text(&self, text: String) -> Result<(), NvModStatus>;
        /// Returns whether the system clipboard currently holds non-empty text.
        fn has_text(&self) -> Result<bool, NvModStatus>;
        /// Clears the system clipboard contents.
        fn clear(&self) -> Result<(), NvModStatus>;
        /// Asynchronously reads UTF-8 text from the system clipboard (returns empty when no text is present).
        /// On Web this uses `navigator.clipboard.readText()`, which may ask the user for permission.
        async fn read_text_async(&self) -> Result<Option<String>, NvModStatus>;
        /// Asynchronously writes UTF-8 text into the system clipboard.
        /// On Web this uses `navigator.clipboard.writeText()`.
        async fn write_text_async(&self, text: String) -> Result<(), NvModStatus>;
        /// Reads available rich representations (plain text, HTML, RTF) from the system clipboard
        /// (returns empty when no supported representation is present).
        fn read_rich(&self) -> Result<Option<RichClipboardPayload>, NvModStatus>;
        /// Writes multiple representations (plain text, HTML, RTF) simultaneously into the system
        /// clipboard. Fails with `InvalidArg` when every representation is empty.
        fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), NvModStatus>;
        /// Returns whether the system clipboard currently advertises the requested format.
        fn has_format(&self, format: ClipboardFormat) -> Result<bool, NvModStatus>;
        /// Asynchronously reads available rich representations (plain text, HTML, RTF).
        async fn read_rich_async(&self) -> Result<Option<RichClipboardPayload>, NvModStatus>;
        /// Asynchronously writes multiple rich representations simultaneously.
        async fn write_rich_async(&self, payload: RichClipboardPayload) -> Result<(), NvModStatus>;
        /// Reads raw PNG image bytes from the system clipboard (returns empty when absent).
        fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus>;
        /// Writes raw PNG image bytes into the system clipboard.
        fn write_image_png(&self, png: Vec<u8>) -> Result<(), NvModStatus>;
        /// Asynchronously reads PNG image bytes from the system clipboard (returns empty when absent).
        async fn read_image_png_async(&self) -> Result<Option<Vec<u8>>, NvModStatus>;
        /// Asynchronously writes raw PNG image bytes into the system clipboard.
        async fn write_image_png_async(&self, png: Vec<u8>) -> Result<(), NvModStatus>;
        /// Reads copied file paths or `file://` URIs from the clipboard (returns empty when absent).
        fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus>;
        /// Writes file paths or `file://` URIs into the system clipboard. An empty list fails
        /// with `InvalidArg`.
        fn write_files(&self, paths: Vec<String>) -> Result<(), NvModStatus>;
        /// Asynchronously reads copied file paths or `file://` URIs from the system clipboard.
        async fn read_files_async(&self) -> Result<Option<Vec<String>>, NvModStatus>;
        /// Asynchronously writes file paths or `file://` URIs into the system clipboard.
        async fn write_files_async(&self, paths: Vec<String>) -> Result<(), NvModStatus>;
    }
}
pub use ffi::*;
