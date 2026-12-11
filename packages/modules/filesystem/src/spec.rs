#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "filesystem")]
pub mod ffi {
    /// Well-known directory categories you can resolve with `standard_path`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum StandardPathKind {
        /// App data directory, e.g. for databases and saved state.
        Data = 1,
        /// Cache directory for files the app can recreate.
        Cache = 2,
        /// Directory for app configuration files.
        Config = 3,
        /// Directory for temporary files.
        Temp = 4,
        /// The user's documents directory.
        Documents = 5,
        /// The user's downloads directory.
        Downloads = 6,
    }

    /// File-type filter shown in the open and save dialogs.
    #[nv_hybrid_struct]
    pub struct FileFilter {
        /// Label shown for the filter in the dialog, e.g. `"Images"`.
        pub name: String,
        /// File extensions the filter matches, e.g. `["png", "jpg"]`.
        pub extensions: Vec<String>,
    }

    /// Options for `DirectFilesystemClient::pick_files`.
    #[nv_hybrid_struct]
    pub struct FilePickerOptions {
        /// Dialog window title, e.g. `Some("Choose images".into())`; `None` uses the default.
        pub title: Option<String>,
        /// Directory the dialog opens in, e.g. `Some("/Users/ann/Pictures".into())`; `None` leaves
        /// the choice to the OS.
        pub initial_dir: Option<String>,
        /// Filters offered in the dialog; empty means no filter.
        pub filters: Vec<FileFilter>,
        /// `true` lets the user select several items; `false` allows one.
        pub allow_multiple: bool,
        /// `true` picks directories instead of files.
        pub pick_directories: bool,
    }

    /// Options for `DirectFilesystemClient::save_file`.
    #[nv_hybrid_struct]
    pub struct SaveFileOptions {
        /// Dialog window title, e.g. `Some("Export report".into())`; `None` uses the default.
        pub title: Option<String>,
        /// Suggested file name, e.g. `Some("report.pdf".into())`; `None` suggests none.
        pub default_name: Option<String>,
        /// Directory the dialog opens in, e.g. `Some("/Users/ann/Documents".into())`; `None`
        /// leaves the choice to the OS.
        pub initial_dir: Option<String>,
        /// Filters offered in the dialog; empty means no filter.
        pub filters: Vec<FileFilter>,
    }

    /// Standard directory lookup and native open/save dialogs.
    #[nv_hybrid_module(
        name = "Filesystem",
        binding = "direct",
        impl = "host",
        interface_id = 0x0011
    )]
    pub trait FilesystemSpec {
        /// Returns the absolute path of the given standard directory as a string, e.g.
        /// `"/Users/ann/Documents"`, or an error status if it cannot be resolved.
        fn standard_path(&self, kind: StandardPathKind) -> Result<String, NvModStatus>;
        /// Shows the native open dialog and waits for the user. Returns the chosen paths, e.g.
        /// `["/Users/ann/a.png"]`, `Err(NvModStatus::Cancelled)` if the user cancelled, or
        /// another error status on failure.
        async fn pick_files(&self, opts: FilePickerOptions) -> Result<Vec<String>, NvModStatus>;
        /// Shows the native save dialog and waits for the user. Returns the chosen path,
        /// or `None` if the user cancelled.
        async fn save_file(&self, opts: SaveFileOptions) -> Result<Option<String>, NvModStatus>;
    }
}
pub use ffi::*;
