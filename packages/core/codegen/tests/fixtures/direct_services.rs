//! Comprehensive Direct-First Hybrid FFI specification covering all Phase 2 & Phase 3 shapes:
//! - `#[repr(u8)]` non-zero-based enums & `#[repr(i32)]` negative error enums
//! - 12-byte POD structs (`ThemeSnapshot`) & nested non-POD structs (`FilePickerOptions`, `PickedFile`)
//! - `impl = "rust"` (both `stateless = true` and stateful) with sync + `async fn`
//! - `impl = "host"` with POD returns, `Option<String>`, `Option<Vec<u8>>`, `#[optional]`,
//!   `async fn` + custom error enum, `#[event]`, and `#[event(retained)]`
//! - `wire = true` (default) & `wire = false`


/// System color scheme (`#[repr(u8)]`, intentionally non-zero-based so zero-init is invalid).

#[nve_hybrid_spec(namespace = "direct_services")]
pub mod ffi {
    #[nve_hybrid_enum]
    #[repr(u8)]
    pub enum ColorScheme {
        Light = 1,
        Dark = 2,
        System = 3,
    }

    /// Reduced-motion accessibility preference (`#[repr(u8)]`).
    #[nve_hybrid_enum]
    #[repr(u8)]
    pub enum MotionPreference {
        Full = 0,
        Reduced = 1,
    }

    /// Custom negative error enum (`#[repr(i32)]`, every discriminant `< 0`).
    #[nve_hybrid_enum]
    #[repr(i32)]
    pub enum DialogError {
        Cancelled = -100,
        InvalidFilter = -101,
        Unsupported = -102,
    }

    /// 12-byte POD snapshot of the host's appearance & accessibility state.
    #[nve_hybrid_struct]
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
    #[nve_hybrid_struct]
    pub struct FileFilter {
        pub label: String,
        pub extensions: Vec<String>,
    }

    /// Options passed to native file-picker dialogs.
    #[nve_hybrid_struct]
    pub struct FilePickerOptions {
        pub title: Option<String>,
        pub multiple: bool,
        pub filters: Vec<FileFilter>,
    }

    /// Metadata for a user-selected file returned from a native dialog.
    #[nve_hybrid_struct]
    pub struct PickedFile {
        pub path: String,
        pub name: String,
        pub size_bytes: u64,
    }

    /// Stateless Rust-implemented direct module (`nve_mod_direct_math_*`).
    #[nve_hybrid_module(name = "DirectMath", binding = "direct", impl = "rust", stateless = true)]
    pub trait DirectMathSpec {
        fn add(a: i64, b: i64) -> i64;
        fn format_label(prefix: &str, value: i32) -> String;
        fn xor_bytes(data: &[u8], key: u8) -> Vec<u8>;
        fn checked_div(a: i64, b: i64) -> Result<i64, NveModStatus>;
        fn parse_non_empty(raw: Option<String>) -> Result<Option<String>, String>;
        fn echo_theme(snapshot: ThemeSnapshot) -> ThemeSnapshot;
        async fn compute_async(seed: u64) -> Result<String, NveModStatus>;
    }

    /// Stateful Rust-implemented direct module (`nve_mod_direct_counter_*`).
    #[nve_hybrid_module(name = "DirectCounter", binding = "direct", impl = "rust", wire = false)]
    pub trait DirectCounterSpec {
        fn increment(&mut self, delta: i32) -> i32;
        fn get_optional_tag(&self) -> Result<Option<String>, NveModStatus>;
        fn set_tag(&mut self, tag: Option<String>) -> Result<(), NveModStatus>;
        fn set_theme(&mut self, theme: Option<ThemeSnapshot>) -> Option<ThemeSnapshot>;
    }

    /// Host-implemented system theme service (`NveModSystemThemeHostOps` + retained snapshot event).
    #[nve_hybrid_module(name = "SystemTheme", binding = "direct", impl = "host")]
    pub trait SystemThemeSpec {
        fn current(&self) -> Result<ThemeSnapshot, NveModStatus>;
        fn set_preferred_scheme(&self, scheme: ColorScheme) -> Result<(), NveModStatus>;
        #[event(retained)]
        fn on_theme_changed(&self, snapshot: ThemeSnapshot);
    }

    /// Host-implemented clipboard service (`Option<String>`, `Option<Vec<u8>>`, `#[optional]`, event).
    #[nve_hybrid_module(name = "Clipboard", binding = "direct", impl = "host")]
    pub trait ClipboardSpec {
        fn read_text(&self) -> Result<Option<String>, NveModStatus>;
        fn write_text(&self, text: &str) -> Result<(), NveModStatus>;
        fn read_bytes(&self, mime: &str) -> Result<Option<Vec<u8>>, NveModStatus>;
        fn write_bytes(&self, mime: &str, data: &[u8]) -> Result<(), NveModStatus>;
        #[optional]
        fn clear(&self) -> Result<(), NveModStatus>;
        #[event]
        fn on_changed(&self, sequence: u64);
        #[event]
        fn on_text_changed(&self, text: Option<String>);
    }

    /// Host-implemented native file dialog (`async fn`, nested non-POD structs, custom error enum).
    #[nve_hybrid_module(name = "FileDialog", binding = "direct", impl = "host")]
    pub trait FileDialogSpec {
        async fn open_files(
            &self,
            options: FilePickerOptions,
        ) -> Result<Option<Vec<PickedFile>>, DialogError>;
        async fn pick_folder(&self, title: Option<String>) -> Result<Option<String>, NveModStatus>;
    }
}
pub use ffi::*;
