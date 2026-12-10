//! Direct-FFI host interface spec for `nativeview-media-picker` (`interface_id = 0x0021`).

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "media_picker")]
pub mod ffi {
    /// Kind of a selected or captured media item.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum MediaKind {
        /// Still image (JPEG, PNG, HEIC, WebP, etc.).
        Image = 1,
        /// Video asset (MP4, MOV, WebM, etc.).
        Video = 2,
        /// Apple Live Photo (still image paired with motion clip).
        LivePhoto = 3,
    }

    /// Filter restricting which media asset types a picker presents.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum MediaFilter {
        /// Still images only.
        Images = 1,
        /// Videos only.
        Videos = 2,
        /// Both still images and videos.
        ImagesAndVideos = 3,
        /// Live Photos (falls back to images on platforms without Live Photos).
        LivePhotos = 4,
    }

    /// Capture mode requested from the OS system camera sheet.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum MediaCaptureMode {
        /// Capture a still photograph.
        Photo = 1,
        /// Capture a video clip.
        Video = 2,
    }

    /// Preferred camera facing direction hint for the OS system camera sheet.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum MediaCameraFacing {
        /// Let the OS camera sheet choose its default lens.
        Unspecified = 0,
        /// Prefer the rear/environment-facing camera.
        Back = 1,
        /// Prefer the front/user-facing camera.
        Front = 2,
    }

    /// Reason an embedded inline picker session closed.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum EmbeddedCloseReason {
        /// Closed explicitly by the app calling `close_embedded`.
        Programmatic = 0,
        /// Dismissed by the user inside the picker chrome.
        UserDismissed = 1,
        /// Host surface detached or OS reclaimed the out-of-process picker session.
        HostDetached = 2,
    }

    /// 8-byte C-ABI POD capability advertisement (zero heap allocation).
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct MediaPickerCapabilities {
        /// Host can present a zero-permission modal photo/media picker (`pick_media`).
        #[offset(0)]
        pub supports_photo_picker: bool,
        /// Host can mount an out-of-process embedded inline photo grid (`open_embedded`).
        #[offset(1)]
        pub supports_embedded_picker: bool,
        /// Host can launch the OS system camera capture sheet (`capture_media`).
        #[offset(2)]
        pub supports_system_camera: bool,
        /// Host supports video selection/capture in addition to still images.
        #[offset(3)]
        pub supports_video: bool,
        /// Host supports multi-item selection (`max_selection != 1`).
        #[offset(4)]
        pub supports_multi_select: bool,
        /// Host preserves numbered selection order (`ordered_selection`).
        #[offset(5)]
        pub supports_ordered_selection: bool,
        /// Reserved padding byte (must be 0).
        #[offset(6)]
        pub reserved0: u8,
        /// Reserved padding byte (must be 0).
        #[offset(7)]
        pub reserved1: u8,
    }

    /// Options for Tier 1 modal zero-permission media selection (`pick_media`).
    #[nv_hybrid_struct]
    pub struct MediaPickerOptions {
        /// Media asset types to present.
        pub filter: MediaFilter,
        /// Maximum items the user may select (`1` = single select; `0` = up to policy cap).
        pub max_selection: u32,
        /// Show numbered selection badges and preserve selection order where supported.
        pub ordered_selection: bool,
        /// Request a fast local thumbnail URI/path alongside each picked item when available.
        pub include_thumbnails: bool,
        /// Optional stable asset IDs already selected in the caller's composer.
        pub preselected_asset_ids: Vec<String>,
    }

    /// Options for Tier 1 OS system camera capture (`capture_media`).
    #[nv_hybrid_struct]
    pub struct SystemCaptureOptions {
        /// Capture a still photo or a video clip.
        pub mode: MediaCaptureMode,
        /// Preferred camera facing direction hint.
        pub facing: MediaCameraFacing,
        /// Optional maximum video duration in seconds (`0` = platform default).
        pub max_video_duration_secs: u32,
    }

    /// Options for Tier 2 embedded inline photo picker (`open_embedded` / `update_embedded`).
    #[nv_hybrid_struct]
    pub struct EmbeddedPickerOptions {
        /// Media asset types to present in the inline grid.
        pub filter: MediaFilter,
        /// Maximum items the user may select (`1` = single select; `0` = up to policy cap).
        pub max_selection: u32,
        /// Show numbered selection badges and preserve selection order.
        pub ordered_selection: bool,
        /// Emit `selection_changed` continuously on every tap without dismissing the inline grid.
        pub continuous_selection: bool,
        /// Show the OS picker's built-in search bar when supported.
        pub show_search_bar: bool,
        /// Show album/collection navigation chrome when supported.
        pub show_albums: bool,
        /// Optional packed RGBA8 accent color (`0` = OS default tint).
        pub accent_color_rgba: u32,
        /// Optional stable asset IDs preselected when opening/updating the inline picker.
        pub preselected_asset_ids: Vec<String>,
    }

    /// Metadata and scoped file/URI handle for one selected or captured media item.
    #[nv_hybrid_struct]
    pub struct PickedMedia {
        /// Stable picker-scoped asset identifier (used for continuous deselection/reordering).
        pub asset_id: String,
        /// Scoped local file path, Android `content://` URI, or Web `blob:` URL.
        pub uri_or_path: String,
        /// MIME type (e.g. `image/jpeg`, `image/heic`, `video/mp4`).
        pub mime_type: String,
        /// Media kind classification.
        pub kind: MediaKind,
        /// Pixel width (`0` if unknown without decoding).
        pub width: u32,
        /// Pixel height (`0` if unknown without decoding).
        pub height: u32,
        /// Video duration in milliseconds (`0` for still images).
        pub duration_ms: u64,
        /// File size in bytes (`0` if unknown).
        pub file_size_bytes: u64,
        /// Optional fast preview thumbnail path/URI.
        pub thumbnail_uri: Option<String>,
    }

    /// Cross-platform zero-permission media picker & system camera capture service (`interface_id = 0x0021`).
    #[nv_hybrid_module(
        name = "MediaPicker",
        binding = "direct",
        impl = "host",
        interface_id = 0x0021,
        surface_scoped = true,
        contract = "crate::MediaPickerRules"
    )]
    pub trait MediaPickerSpec {
        /// Returns the host's native media-picker capability flags (8-byte POD, 0-alloc).
        fn capabilities(&self) -> Result<MediaPickerCapabilities, NvModStatus>;
        /// Presents the Tier 1 modal zero-permission photo/video picker asynchronously.
        /// Returns an empty `Vec` when the user cancels.
        async fn pick_media(
            &self,
            opts: MediaPickerOptions,
        ) -> Result<Vec<PickedMedia>, NvModStatus>;
        /// Launches the Tier 1 OS system camera sheet asynchronously.
        /// Returns `Ok(None)` when the user cancels.
        async fn capture_media(
            &self,
            opts: SystemCaptureOptions,
        ) -> Result<Option<PickedMedia>, NvModStatus>;
        /// Opens a surface-owned Tier 2 embedded inline photo picker session and returns its non-zero `picker_id`.
        fn open_embedded(&self, opts: EmbeddedPickerOptions) -> Result<u32, NvModStatus>;
        /// Updates selection limit, accent, or preselected items on an open embedded picker session.
        fn update_embedded(
            &self,
            picker_id: u32,
            opts: EmbeddedPickerOptions,
        ) -> Result<(), NvModStatus>;
        /// Programmatically deselects one or more `asset_ids` in an open continuous embedded picker.
        fn deselect_items(
            &self,
            picker_id: u32,
            asset_ids: Vec<String>,
        ) -> Result<(), NvModStatus>;
        /// Closes and releases an embedded inline picker session owned by the caller.
        fn close_embedded(&self, picker_id: u32) -> Result<(), NvModStatus>;

        /// Fired whenever the user adds, removes, or reorders items in a Tier 2 embedded picker.
        #[event]
        fn selection_changed(&self, picker_id: u32, items: Vec<PickedMedia>);
        /// Fired when a Tier 2 embedded picker session closes or detaches.
        #[event]
        fn embedded_closed(&self, picker_id: u32, reason: EmbeddedCloseReason);
        /// Fired when an asynchronous picker error occurs on `picker_id` (`0` for modal operations).
        #[event]
        fn error(&self, picker_id: u32, code: i32, message: String);
    }
}

pub use ffi::*;
