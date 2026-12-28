#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "drag_out")]
pub mod ffi {
    /// Semantic drop operation aligned 1:1 with `NV_DROP_EFFECT_*` (`0..=3`).
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum DragOperation {
        /// Drag was cancelled or rejected by the target.
        None = 0,
        /// Target copied the dragged item(s).
        Copy = 1,
        /// Target moved the dragged item(s).
        Move = 2,
        /// Target created a link/reference to the dragged item(s).
        Link = 3,
    }

    /// Representation category of one exported drag-out item.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum DragItemKind {
        /// Plain text (`text/plain`) or rich text (`text/html`, `text/markdown`).
        Text = 1,
        /// URL / URI (`text/uri-list`, `public.url`).
        Uri = 2,
        /// Local filesystem path (`NSURL` / `CF_HDROP` / `GdkFileList` / `FileProvider`).
        File = 3,
        /// Encoded image bytes (`image/png`, `image/jpeg`, `image/webp`) with optional filename.
        Image = 4,
        /// Arbitrary MIME-typed bytes with optional filename promise.
        Bytes = 5,
    }

    /// Visual drag preview image mode.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum DragPreviewKind {
        /// Use the OS default drag ghost or icon.
        Default = 0,
        /// Custom RGBA8888 bitmap (`bytes.len() == width * height * 4`).
        RgbaImage = 1,
        /// Custom encoded image bytes (PNG/JPEG/WebP).
        EncodedImage = 2,
        /// Native rounded pill/badge rendered by the host with `label` and optional `badge_count`.
        LabelBadge = 3,
    }

    /// Lifecycle phase of an active cross-app drag-out session.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum DragOutPhase {
        /// OS drag session began.
        Started = 1,
        /// OS drag cursor moved.
        Moved = 2,
        /// OS drag session ended with a completed or rejected drop.
        Ended = 3,
        /// OS drag session was cancelled (`Escape`, focus loss, or programmatic cancel).
        Cancelled = 4,
    }

    /// Platform capability matrix returned by `capabilities`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct DragOutCapabilities {
        /// `true` if the host can initiate cross-app OS drag-out sessions.
        #[offset(0)]
        pub supports_drag_out: bool,
        /// `true` if local filesystem path items (`DragItemKind::File`) are supported.
        #[offset(1)]
        pub supports_files: bool,
        /// `true` if in-memory image items (`DragItemKind::Image`) are supported.
        #[offset(2)]
        pub supports_images: bool,
        /// `true` if custom drag preview images (`RgbaImage`, `EncodedImage`, `LabelBadge`) are supported.
        #[offset(3)]
        pub supports_custom_preview: bool,
        /// `true` if multiple items can be dragged together in one session.
        #[offset(4)]
        pub supports_multi_item: bool,
        /// `true` if drag initiation must occur within an active pointer/dragstart gesture.
        #[offset(5)]
        pub requires_pointer_gesture: bool,
        /// Reserved; always `0`.
        #[offset(6)]
        pub reserved0: u8,
        /// Reserved; always `0`.
        #[offset(7)]
        pub reserved1: u8,
    }

    /// One exported payload item inside a [`DragOutRequest`].
    #[nv_hybrid_struct]
    pub struct DragOutItem {
        /// Item kind (`Text`, `Uri`, `File`, `Image`, `Bytes`).
        pub kind: DragItemKind,
        /// Canonical MIME type without parameters (e.g. `"text/plain"`, `"image/png"`).
        /// When empty, defaults to `"text/plain"` for `Text`, `"text/uri-list"` for `Uri`, or
        /// is inferred from the path extension for `File`.
        pub mime_type: String,
        /// UTF-8 content for `Text`, URL for `Uri`, or local path for `File`.
        pub text: Option<String>,
        /// Suggested single portable filename (no path separators) for `Image`/`Bytes`/`File`
        /// file promises and downloads.
        pub filename: Option<String>,
        /// Raw payload bytes for `Image` or `Bytes`.
        pub bytes: Vec<u8>,
    }

    /// Custom drag preview image or native badge attached to a drag-out session.
    #[nv_hybrid_struct]
    pub struct DragPreview {
        /// Preview mode (`Default`, `RgbaImage`, `EncodedImage`, `LabelBadge`).
        pub kind: DragPreviewKind,
        /// Optional caption for `LabelBadge` or fallback ghost label.
        pub label: Option<String>,
        /// MIME type when `kind == EncodedImage` (e.g. `"image/png"`).
        pub mime_type: Option<String>,
        /// Raw RGBA8888 or encoded image bytes.
        pub bytes: Vec<u8>,
        /// Preview width in pixels (RGBA) or logical points (badge/encoded).
        pub width: u32,
        /// Preview height in pixels (RGBA) or logical points (badge/encoded).
        pub height: u32,
        /// Display scale factor (`0.0` defaults to `1.0`).
        pub scale_factor: f32,
        /// Cursor hotspot X relative to preview top-left.
        pub hotspot_x: f32,
        /// Cursor hotspot Y relative to preview top-left.
        pub hotspot_y: f32,
        /// Optional multi-item badge count (`0` = automatic when dragging multiple items).
        pub badge_count: u32,
    }

    /// Parameters describing a cross-app OS drag-out session.
    #[nv_hybrid_struct]
    pub struct DragOutRequest {
        /// One or more items (`1..=64`) to export to the OS drag session.
        pub items: Vec<DragOutItem>,
        /// Bitmask of permitted operations (`0x01` Copy, `0x02` Move, `0x04` Link; non-zero).
        pub allowed_operations: u8,
        /// Logical X coordinate where the drag gesture originated.
        pub origin_x: f32,
        /// Logical Y coordinate where the drag gesture originated.
        pub origin_y: f32,
        /// Optional custom drag preview.
        pub preview: Option<DragPreview>,
    }

    /// Terminal outcome settled when the OS drag-out session finishes.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct DragOutResult {
        /// Monotonic session identifier assigned by the host.
        #[offset(0)]
        pub session_id: u32,
        /// Resulting operation negotiated with the drop target (`DragOperation::None` if cancelled or rejected).
        #[offset(4)]
        pub operation: DragOperation,
        /// `true` if a target accepted the drop.
        #[offset(5)]
        pub accepted: bool,
        /// `true` if the drag was cancelled before dropping.
        #[offset(6)]
        pub cancelled: bool,
        /// Reserved; always `0`.
        #[offset(7)]
        pub reserved0: u8,
    }

    /// Push event describing drag-out session lifecycle progress.
    #[repr(C)]
    #[nv_hybrid_struct(size = 16)]
    pub struct DragOutSessionEvent {
        /// Session identifier assigned by the host.
        #[offset(0)]
        pub session_id: u32,
        /// Lifecycle phase (`Started`, `Moved`, `Ended`, `Cancelled`).
        #[offset(4)]
        pub phase: DragOutPhase,
        /// Current or final operation.
        #[offset(5)]
        pub operation: DragOperation,
        /// Reserved; always `0`.
        #[offset(6)]
        pub reserved0: u8,
        /// Reserved; always `0`.
        #[offset(7)]
        pub reserved1: u8,
        /// Screen/surface logical X coordinate.
        #[offset(8)]
        pub screen_x: f32,
        /// Screen/surface logical Y coordinate.
        #[offset(12)]
        pub screen_y: f32,
    }

    /// Native OS cross-app drag-out source host capability.
    #[nv_hybrid_module(
        name = "DragOut",
        binding = "direct",
        impl = "host",
        contract = "crate::DragOutRules"
    )]
    pub trait DragOutSpec {
        /// Reports which drag-out features this platform supports.
        fn capabilities(&self) -> Result<DragOutCapabilities, NvModStatus>;
        /// Begins a native OS cross-app drag session and settles with its [`DragOutResult`].
        async fn start_drag(&self, request: DragOutRequest) -> Result<DragOutResult, NvModStatus>;
        /// Programmatically cancels an in-flight drag-out session if active and supported.
        fn cancel_drag(&self) -> Result<bool, NvModStatus>;

        /// Emitted as a drag-out session starts, moves, ends, or cancels.
        #[event]
        fn session_changed(&self, event: DragOutSessionEvent);
    }
}
pub use ffi::*;
