#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "linking")]
pub mod ffi {
    /// Vertical anchor position for the iOS App Clip `SKOverlay` ("Get Full App") banner.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AppClipOverlayPosition {
        /// Anchored at the bottom edge of the screen (`SKOverlayPositionBottom`).
        Bottom = 0,
        /// Raised above a bottom bar (`SKOverlayPositionBottomRaised`).
        BottomRaised = 1,
    }

    /// External URL opening & incoming deep-link host capability.
    ///
    /// Incoming deep links follow one contract (`nativeview_linking::contract`): every host validates each
    /// URL and appends it to a bounded per-process FIFO (16 entries, oldest evicted) tagged with a
    /// target surface (`0` = broadcast) **before** emitting `url_received`. Consumers drain
    /// `take_pending_url()` on mount and on every `url_received`.
    #[nv_hybrid_module(
        name = "Linking",
        binding = "direct",
        impl = "host",
        interface_id = 0x0013,
        contract = "crate::LinkingRules"
    )]
    pub trait LinkingSpec {
        /// Opens an external URL in the platform's default handler.
        fn open_url(&self, url: String) -> Result<(), NvModStatus>;
        /// Reports whether the platform can open `url`.
        fn can_open_url(&self, url: String) -> Result<bool, NvModStatus>;
        /// Atomically pops the oldest queued deep link addressed to the calling surface or broadcast
        /// to every surface (a broadcast entry is claimed by whichever surface drains it first).
        fn take_pending_url(&self) -> Result<Option<String>, NvModStatus>;
        /// Reports whether the host process is running as an iOS App Clip (`NSAppClip` in `Info.plist`).
        /// Always returns `Ok(false)` on non-iOS platforms.
        fn is_app_clip(&self) -> Result<bool, NvModStatus>;
        /// Presents the iOS StoreKit App Clip overlay (`SKOverlay`) prompting the user to install
        /// the full app. Returns `Err(NvModStatus::Unsupported)` on non-iOS platforms or outside an App Clip.
        fn present_app_clip_overlay(&self, position: AppClipOverlayPosition) -> Result<(), NvModStatus>;
        /// Dismisses any currently presented iOS StoreKit App Clip overlay (`SKOverlay`).
        /// Returns `Err(NvModStatus::Unsupported)` on non-iOS platforms or outside an App Clip.
        fn dismiss_app_clip_overlay(&self) -> Result<(), NvModStatus>;
        /// Payload-free wake-up broadcast to every surface: a deep link was queued; each surface drains
        /// `take_pending_url()` (its own targeted and the broadcast entries).
        #[event]
        fn url_received(&self);
    }
}
pub use ffi::*;
