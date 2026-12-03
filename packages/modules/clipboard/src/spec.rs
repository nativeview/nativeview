#[nve_hybrid_macros::nve_hybrid_spec(namespace = "clipboard")]
pub mod ffi {
    /// OS clipboard host capability (`interface_id = 0x0010`).
    #[nve_hybrid_module(
        name = "Clipboard",
        binding = "direct",
        impl = "host",
        interface_id = 0x0010
    )]
    pub trait ClipboardSpec {
        /// Reads the current UTF-8 text from the system clipboard (`Ok(None)` when empty).
        fn read_text(&self) -> Result<Option<String>, NveModStatus>;
        /// Writes UTF-8 text into the system clipboard.
        fn write_text(&self, text: String) -> Result<(), NveModStatus>;
        /// Returns whether the system clipboard currently holds non-empty text.
        fn has_text(&self) -> Result<bool, NveModStatus>;
        /// Clears the system clipboard contents.
        fn clear(&self) -> Result<(), NveModStatus>;
        /// Asynchronously reads UTF-8 text from the system clipboard (`Ok(None)` when empty).
        /// Native sync hosts complete inline via `on_done`; browsers bridge `navigator.clipboard.readText()`.
        async fn read_text_async(&self) -> Result<Option<String>, NveModStatus>;
        /// Asynchronously writes UTF-8 text into the system clipboard.
        /// Native sync hosts complete inline via `on_done`; browsers bridge `navigator.clipboard.writeText()`.
        async fn write_text_async(&self, text: String) -> Result<(), NveModStatus>;
    }
}
pub use ffi::*;
