#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "linking")]
pub mod ffi {
    /// External URL opening & incoming deep-link host capability (`interface_id = 0x0013`).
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
        /// Payload-free wake-up broadcast to every surface: a deep link was queued; each surface drains
        /// `take_pending_url()` (its own targeted and the broadcast entries).
        #[event]
        fn url_received(&self);
    }
}
pub use ffi::*;
