#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "share")]
pub mod ffi {
    /// Final user outcome returned after presenting an OS share sheet.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum ShareOutcome {
        /// The user completed sharing via a destination app or action.
        Completed = 1,
        /// The user dismissed or cancelled the share sheet without sharing.
        Dismissed = 2,
    }

    /// One in-memory file. The name is a single portable filename, never a path.
    #[nv_hybrid_struct]
    pub struct ShareFile {
        /// Filename presented to the recipient, including its extension.
        pub name: String,
        /// MIME type without parameters.
        pub mime_type: String,
        /// File contents, including zero-length files.
        pub data: Vec<u8>,
    }

    /// Content payload presented to the native OS share sheet or Web Share API.
    ///
    /// At least one of non-empty `text`, non-empty `url`, non-empty `file_paths`, or `attachment` must be supplied.
    #[nv_hybrid_struct]
    pub struct SharePayload {
        /// Optional sheet/chooser title shown by the platform share UI.
        pub title: Option<String>,
        /// Optional plain text message body to share.
        pub text: Option<String>,
        /// Optional URL to share (`http://`, `https://`, or `mailto:` only).
        pub url: Option<String>,
        /// Optional bounded list of local file paths or `content://` URIs (up to 16).
        pub file_paths: Vec<String>,
        /// Optional email/message subject line used by Mail and messaging targets.
        pub subject: Option<String>,
        /// Optional in-memory file.
        pub attachment: Option<ShareFile>,
    }

    /// Result returned when an asynchronous share operation settles.
    #[nv_hybrid_struct]
    pub struct ShareResult {
        /// Whether the user completed sharing or dismissed the sheet.
        pub outcome: ShareOutcome,
        /// Optional platform destination identifier (e.g., Apple `UIActivityType` / service title).
        pub activity_type: Option<String>,
    }

    /// Native OS share sheet host capability.
    #[nv_hybrid_module(
        name = "Share",
        binding = "direct",
        impl = "host",
        contract = "crate::ShareRules"
    )]
    pub trait ShareSpec {
        /// Reports whether the current platform/runtime can present a native share sheet.
        fn can_share(&self) -> Result<bool, NvModStatus>;
        /// Presents the native OS share sheet for `payload` and settles with [`ShareResult`].
        async fn share(&self, payload: SharePayload) -> Result<ShareResult, NvModStatus>;
    }
}
pub use ffi::*;
