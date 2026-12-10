//! Shared state for the zero-permission media-picker showcase (Video 2 detent sheet +
//! Video 3 morphing `+` popover & progressive `CameraPreview` `LiveTransfer` upgrade).

use nativeview_media_picker::{MediaKind, PickedMedia};

/// Active showcase pattern tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowcaseMode {
    /// Video 3: `+` popover morphing into an inline embedded Photos grid or progressive Camera card.
    MorphPopover,
    /// Video 2: multi-tab draggable detent attachment sheet (Gallery / File / Camera / Location).
    DetentSheet,
}

/// Active state of the Video 3 `+` attachment popover morph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopoverStage {
    Closed,
    Menu,
    EmbeddedPhotos,
    InlineCamera,
}

/// Active tab inside the Video 2 multi-tab detent attachment sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetTab {
    Gallery,
    File,
    Camera,
    Location,
}

impl SheetTab {
    pub const ALL: [Self; 4] = [Self::Gallery, Self::File, Self::Camera, Self::Location];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Gallery => "Gallery",
            Self::File => "File",
            Self::Camera => "Camera",
            Self::Location => "Location",
        }
    }

    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Gallery => "sheet-tab-gallery",
            Self::File => "sheet-tab-file",
            Self::Camera => "sheet-tab-camera",
            Self::Location => "sheet-tab-location",
        }
    }
}

/// Simulated sample photos for deterministic headless/Skia/Web showcase previews.
pub fn sample_gallery_items() -> Vec<PickedMedia> {
    [
        ("photo-1", "Golden Hour Ridge", 1600, 1200),
        ("photo-2", "Alpine Lake", 1920, 1080),
        ("photo-3", "Palm Sunset", 1200, 1600),
        ("photo-4", "Desert Dunes", 1600, 1200),
        ("photo-5", "City Tram", 1440, 1080),
        ("photo-6", "Botanical Glass", 1200, 1200),
    ]
    .into_iter()
    .map(|(id, _title, width, height)| PickedMedia {
        asset_id: id.to_owned(),
        uri_or_path: format!("sample://{id}.jpg"),
        mime_type: "image/jpeg".to_owned(),
        kind: MediaKind::Image,
        width,
        height,
        duration_ms: 0,
        file_size_bytes: 180_000,
        thumbnail_uri: Some(format!("sample://{id}_thumb.jpg")),
    })
    .collect()
}
