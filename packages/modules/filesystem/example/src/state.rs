//! Pure state model, standard path options, and picker dialog presets for the
//! `nativeview-filesystem` showcase.

use nativeview_filesystem::{FileFilter, FilePickerOptions, SaveFileOptions, StandardPathKind};

/// Selectable `StandardPathKind` option (uses `StandardPathKind` directly).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathKindOption {
    pub test_id: &'static str,
    pub label: &'static str,
    pub kind: StandardPathKind,
}

/// All 6 platform directory categories exposed by `FilesystemSpec::standard_path`.
pub const PATH_KIND_OPTIONS: [PathKindOption; 6] = [
    PathKindOption { test_id: "path-data", label: "Data", kind: StandardPathKind::Data },
    PathKindOption { test_id: "path-cache", label: "Cache", kind: StandardPathKind::Cache },
    PathKindOption { test_id: "path-config", label: "Config", kind: StandardPathKind::Config },
    PathKindOption { test_id: "path-temp", label: "Temp", kind: StandardPathKind::Temp },
    PathKindOption { test_id: "path-documents", label: "Documents", kind: StandardPathKind::Documents },
    PathKindOption { test_id: "path-downloads", label: "Downloads", kind: StandardPathKind::Downloads },
];

/// Selectable file-picker configuration preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickerPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub title: &'static str,
    pub allow_multiple: bool,
    pub pick_directories: bool,
    pub filter_name: &'static str,
    pub extensions: &'static [&'static str],
}

/// Built-in `pick_files` dialog presets.
pub const PICKER_PRESETS: [PickerPreset; 3] = [
    PickerPreset {
        test_id: "picker-doc",
        label: "Single Document",
        title: "Open Document",
        allow_multiple: false,
        pick_directories: false,
        filter_name: "Documents",
        extensions: &["txt", "md", "pdf"],
    },
    PickerPreset {
        test_id: "picker-images",
        label: "Multiple Images",
        title: "Import Images",
        allow_multiple: true,
        pick_directories: false,
        filter_name: "Images",
        extensions: &["png", "jpg", "webp"],
    },
    PickerPreset {
        test_id: "picker-folder",
        label: "Select Folder",
        title: "Choose Workspace Folder",
        allow_multiple: false,
        pick_directories: true,
        filter_name: "",
        extensions: &[],
    },
];

impl PickerPreset {
    /// Builds [`FilePickerOptions`] from this preset.
    #[must_use]
    pub fn to_picker_options(self) -> FilePickerOptions {
        let filters = if self.extensions.is_empty() {
            Vec::new()
        } else {
            vec![FileFilter::new(
                self.filter_name,
                self.extensions.iter().copied(),
            )]
        };
        FilePickerOptions {
            title: Some(self.title.to_owned()),
            initial_dir: Some("/mem/documents".to_owned()),
            filters,
            allow_multiple: self.allow_multiple,
            pick_directories: self.pick_directories,
        }
    }
}

/// Builds default [`SaveFileOptions`] for the showcase Save Dialog action.
#[must_use]
pub fn default_save_options() -> SaveFileOptions {
    SaveFileOptions {
        title: Some("Export Snapshot".to_owned()),
        default_name: Some("snapshot.bin".to_owned()),
        initial_dir: Some("/mem/documents".to_owned()),
        filters: vec![FileFilter::new("Binary Snapshot", ["bin", "nv"])],
    }
}

/// Live readout of Direct-FFI `Filesystem` queries and async dialog results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemReadout {
    pub last_action: String,
    pub resolved_path: Option<String>,
    pub picked_files: Vec<String>,
    pub saved_path: Option<String>,
    pub last_error: Option<String>,
    pub lookups_count: u32,
    pub dialogs_count: u32,
}

impl Default for FilesystemReadout {
    fn default() -> Self {
        Self {
            last_action: "Ready — resolve a standard path or trigger Pick / Save dialogs."
                .to_owned(),
            resolved_path: None,
            picked_files: Vec::new(),
            saved_path: None,
            last_error: None,
            lookups_count: 0,
            dialogs_count: 0,
        }
    }
}
