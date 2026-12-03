#[nve_hybrid_macros::nve_hybrid_spec(namespace = "filesystem")]
pub mod ffi {
    /// Well-known platform directory categories.
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum StandardPathKind {
        Data = 1,
        Cache = 2,
        Config = 3,
        Temp = 4,
        Documents = 5,
        Downloads = 6,
    }

    /// Extension filter displayed by native open/save file dialogs.
    #[nve_hybrid_struct]
    pub struct FileFilter {
        pub name: String,
        pub extensions: Vec<String>,
    }

    /// Options for `DirectFilesystemClient::pick_files`.
    #[nve_hybrid_struct]
    pub struct FilePickerOptions {
        pub title: Option<String>,
        pub initial_dir: Option<String>,
        pub filters: Vec<FileFilter>,
        pub allow_multiple: bool,
        pub pick_directories: bool,
    }

    /// Options for `DirectFilesystemClient::save_file`.
    #[nve_hybrid_struct]
    pub struct SaveFileOptions {
        pub title: Option<String>,
        pub default_name: Option<String>,
        pub initial_dir: Option<String>,
        pub filters: Vec<FileFilter>,
    }

    /// OS standard paths & file picker host capability (`interface_id = 0x0011`).
    #[nve_hybrid_module(
        name = "Filesystem",
        binding = "direct",
        impl = "host",
        interface_id = 0x0011
    )]
    pub trait FilesystemSpec {
        /// Resolves a well-known platform directory path.
        fn standard_path(&self, kind: StandardPathKind) -> Result<String, NveModStatus>;
        /// Opens a native file or directory picker dialog asynchronously without blocking the UI loop.
        async fn pick_files(&self, opts: FilePickerOptions) -> Result<Vec<String>, NveModStatus>;
        /// Opens a native save-file dialog asynchronously (`Ok(None)` when cancelled).
        async fn save_file(&self, opts: SaveFileOptions) -> Result<Option<String>, NveModStatus>;
    }
}
pub use ffi::*;
