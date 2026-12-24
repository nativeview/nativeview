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

    /// Options for picking files or directories.
    #[nv_hybrid_struct]
    pub struct FilePickerOptions {
        /// Optional dialog window title; omitted uses the OS default.
        pub title: Option<String>,
        /// Optional directory the dialog opens in; omitted leaves the choice to the OS.
        pub initial_dir: Option<String>,
        /// Filters offered in the dialog; empty means no filter.
        pub filters: Vec<FileFilter>,
        /// `true` lets the user select several items; `false` allows one.
        pub allow_multiple: bool,
        /// `true` picks directories instead of files.
        pub pick_directories: bool,
    }

    /// Options for the native save-file dialog.
    #[nv_hybrid_struct]
    pub struct SaveFileOptions {
        /// Optional dialog window title; omitted uses the OS default.
        pub title: Option<String>,
        /// Optional suggested file name; omitted suggests none.
        pub default_name: Option<String>,
        /// Optional directory the dialog opens in; omitted leaves the choice to the OS.
        pub initial_dir: Option<String>,
        /// Filters offered in the dialog; empty means no filter.
        pub filters: Vec<FileFilter>,
    }

    /// Capability matrix reported by the active filesystem host.
    #[nv_hybrid_struct]
    pub struct FilesystemCapabilities {
        /// Whether app-private storage (`Data`, `Cache`, `Config`, `Temp`) is supported.
        pub supports_app_storage: bool,
        /// Whether user-visible directories (`Documents`, `Downloads`) are supported.
        pub supports_user_dirs: bool,
        /// Whether native file picking (`pick_files` for files) is supported.
        pub supports_pick_files: bool,
        /// Whether native directory picking (`pick_files` with `pick_directories = true`) is supported.
        pub supports_pick_directories: bool,
        /// Whether saving to an existing file / save-dialog in place is supported.
        pub supports_save_in_place: bool,
        /// Whether URI-based file I/O (`read_file`, `write_file`, `delete_file`) is supported.
        pub supports_file_io: bool,
        /// Whether persistent access grants (`persist_grant`, `resolve_grant`, `release_grant`) are supported.
        pub supports_persistable_grants: bool,
        /// Whether URIs/paths returned by pickers and standard paths are raw filesystem paths.
        pub supports_raw_paths: bool,
    }

    /// Access level requested or checked for a URI grant.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AccessMode {
        /// Read-only access to the target URI.
        Read = 1,
        /// Read and write access to the target URI.
        ReadWrite = 2,
    }

    /// Authorization state for accessing a URI under a given [`AccessMode`].
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum GrantState {
        /// Access is currently granted.
        Granted = 1,
        /// Access requires prompting the user.
        Prompt = 2,
        /// Access is denied.
        Denied = 3,
        /// Grant inspection or prompting is unsupported on this host.
        Unsupported = 4,
    }

    /// Standard directory lookup, native open/save dialogs, URI file I/O, and access grants.
    #[nv_hybrid_module(
        name = "Filesystem",
        binding = "direct",
        impl = "host"
    )]
    pub trait FilesystemSpec {
        /// Returns the capability matrix of the active filesystem host.
        fn capabilities(&self) -> Result<FilesystemCapabilities, NvModStatus>;
        /// Returns the absolute path of the given standard directory as a string, e.g.
        /// `"/path/to/Documents"`, or an error status if it cannot be resolved.
        fn standard_path(&self, kind: StandardPathKind) -> Result<String, NvModStatus>;
        /// Shows the native open dialog and waits for the user. Returns the chosen paths, e.g.
        /// `["/path/to/a.png"]`, or an empty list if the user dismissed the dialog. Fails with
        /// `Cancelled` only when the app cancels the request.
        async fn pick_files(&self, opts: FilePickerOptions) -> Result<Vec<String>, NvModStatus>;
        /// Shows the native save dialog and waits for the user. Returns the chosen path,
        /// or null/absent if the user cancelled.
        async fn save_file(&self, opts: SaveFileOptions) -> Result<Option<String>, NvModStatus>;
        /// Reads the full byte contents of the file identified by `uri`.
        async fn read_file(&self, uri: String) -> Result<Vec<u8>, NvModStatus>;
        /// Writes `data` to the file identified by `uri`, creating or truncating it.
        async fn write_file(&self, uri: String, data: Vec<u8>) -> Result<(), NvModStatus>;
        /// Deletes the file identified by `uri`.
        async fn delete_file(&self, uri: String) -> Result<(), NvModStatus>;
        /// Persists an access grant for `uri` under `mode` and returns an opaque grant token.
        async fn persist_grant(&self, uri: String, mode: AccessMode) -> Result<String, NvModStatus>;
        /// Resolves a previously persisted grant `token` back to a usable URI.
        async fn resolve_grant(&self, token: String) -> Result<String, NvModStatus>;
        /// Checks the current grant state for `uri` under `mode`.
        async fn check_grant(&self, uri: String, mode: AccessMode) -> Result<GrantState, NvModStatus>;
        /// Requests access to `uri` under `mode` and returns the resulting grant state.
        async fn request_grant(&self, uri: String, mode: AccessMode) -> Result<GrantState, NvModStatus>;
        /// Releases a previously persisted grant `token`.
        async fn release_grant(&self, token: String) -> Result<(), NvModStatus>;
    }
}
pub use ffi::*;
