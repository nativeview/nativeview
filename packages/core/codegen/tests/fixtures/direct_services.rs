//! Comprehensive Direct-First Hybrid FFI specification covering all Phase 2 & Phase 3 shapes:
//! - `#[repr(u8)]` non-zero-based enums & `#[repr(i32)]` negative error enums
//! - 12-byte POD structs (`ThemeSnapshot`) & nested non-POD structs (`FilePickerOptions`, `PickedFile`)
//! - `impl = "rust"` (both `stateless = true` and stateful) with sync + `async fn`
//! - `impl = "host"` with POD returns, `Option<String>`, `Option<Vec<u8>>`, `#[optional]`,
//!   `async fn` + custom error enum, `#[event]`, and `#[event(retained)]`
//! - `wire = true` (default) & `wire = false`


/// System color scheme (`#[repr(u8)]`, intentionally non-zero-based so zero-init is invalid).

#[nativeview_hybrid_spec(namespace = "direct_services")]
pub mod ffi {
    #[nv_hybrid_enum]
    #[repr(u8)]
    pub enum ColorScheme {
        Light = 1,
        Dark = 2,
        System = 3,
    }

    /// Reduced-motion accessibility preference (`#[repr(u8)]`).
    #[nv_hybrid_enum]
    #[repr(u8)]
    pub enum MotionPreference {
        Full = 0,
        Reduced = 1,
    }

    /// Custom negative error enum (`#[repr(i32)]`, every discriminant `< 0`).
    #[nv_hybrid_enum]
    #[repr(i32)]
    pub enum DialogError {
        Cancelled = -100,
        InvalidFilter = -101,
        Unsupported = -102,
    }

    /// 12-byte POD snapshot of the host's appearance & accessibility state.
    #[nv_hybrid_struct]
    #[repr(C)]
    pub struct ThemeSnapshot {
        pub scheme: ColorScheme,
        pub high_contrast: bool,
        pub motion: MotionPreference,
        pub pad: u8,
        pub accent_rgba: u32,
        pub font_scale: f32,
    }

    /// File extension filter for native open/save dialogs.
    #[nv_hybrid_struct]
    pub struct FileFilter {
        pub label: String,
        pub extensions: Vec<String>,
    }

    /// Options passed to native file-picker dialogs.
    #[nv_hybrid_struct]
    pub struct FilePickerOptions {
        pub title: Option<String>,
        pub multiple: bool,
        pub filters: Vec<FileFilter>,
    }

    /// Metadata for a user-selected file returned from a native dialog.
    #[nv_hybrid_struct]
    pub struct PickedFile {
        pub path: String,
        pub name: String,
        pub size_bytes: u64,
    }

    /// Stateless Rust-implemented direct module (`nv_mod_direct_math_*`).
    #[nv_hybrid_module(name = "DirectMath", binding = "direct", impl = "rust", stateless = true)]
    pub trait DirectMathSpec {
        fn add(a: i64, b: i64) -> i64;
        fn format_label(prefix: &str, value: i32) -> String;
        fn xor_bytes(data: &[u8], key: u8) -> Vec<u8>;
        fn checked_div(a: i64, b: i64) -> Result<i64, NvModStatus>;
        fn parse_non_empty(raw: Option<String>) -> Result<Option<String>, String>;
        fn echo_theme(snapshot: ThemeSnapshot) -> ThemeSnapshot;
        async fn compute_async(seed: u64) -> Result<String, NvModStatus>;
    }

    /// Stateful Rust-implemented direct module (`nv_mod_direct_counter_*`).
    #[nv_hybrid_module(name = "DirectCounter", binding = "direct", impl = "rust", wire = false)]
    pub trait DirectCounterSpec {
        fn increment(&mut self, delta: i32) -> i32;
        fn get_optional_tag(&self) -> Result<Option<String>, NvModStatus>;
        fn set_tag(&mut self, tag: Option<String>) -> Result<(), NvModStatus>;
        fn set_theme(&mut self, theme: Option<ThemeSnapshot>) -> Option<ThemeSnapshot>;
    }

    /// Host-implemented system theme service (`NvModSystemThemeHostOps` + retained snapshot event).
    #[nv_hybrid_module(name = "SystemTheme", binding = "direct", impl = "host")]
    pub trait SystemThemeSpec {
        fn current(&self) -> Result<ThemeSnapshot, NvModStatus>;
        fn set_preferred_scheme(&self, scheme: ColorScheme) -> Result<(), NvModStatus>;
        #[event(retained)]
        fn on_theme_changed(&self, snapshot: ThemeSnapshot);
    }

    /// Host-implemented clipboard service (`Option<String>`, `Option<Vec<u8>>`, `#[optional]`, event).
    #[nv_hybrid_module(name = "Clipboard", binding = "direct", impl = "host")]
    pub trait ClipboardSpec {
        fn read_text(&self) -> Result<Option<String>, NvModStatus>;
        fn write_text(&self, text: &str) -> Result<(), NvModStatus>;
        fn read_bytes(&self, mime: &str) -> Result<Option<Vec<u8>>, NvModStatus>;
        fn write_bytes(&self, mime: &str, data: &[u8]) -> Result<(), NvModStatus>;
        #[optional]
        fn clear(&self) -> Result<(), NvModStatus>;
        #[event]
        fn on_changed(&self, sequence: u64);
        #[event]
        fn on_text_changed(&self, text: Option<String>);
    }

    /// Host-implemented native file dialog (`async fn`, nested non-POD structs, custom error enum).
    #[nv_hybrid_module(name = "FileDialog", binding = "direct", impl = "host")]
    pub trait FileDialogSpec {
        async fn open_files(
            &self,
            options: FilePickerOptions,
        ) -> Result<Option<Vec<PickedFile>>, DialogError>;
        async fn pick_folder(&self, title: Option<String>) -> Result<Option<String>, NvModStatus>;
    }
}
pub use ffi::*;
