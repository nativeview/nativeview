#![nve_hybrid_namespace(name = "linking")]

/// External URL opening & incoming deep-link host capability (`interface_id = 0x0013`).
#[nve_hybrid_module(
    name = "Linking",
    binding = "direct",
    impl = "host",
    interface_id = 0x0013
)]
pub trait LinkingSpec {
    /// Opens an external URL in the platform's default handler.
    fn open_url(&self, url: String) -> Result<(), NveModStatus>;
    /// Reports whether the platform can open `url`.
    fn can_open_url(&self, url: String) -> Result<bool, NveModStatus>;
    /// Returns the deep-link URL that launched the app, if any.
    fn initial_url(&self) -> Result<Option<String>, NveModStatus>;
    /// Atomically pops the oldest queued cold-start or incoming deep-link URL for this surface.
    fn take_pending_url(&self) -> Result<Option<String>, NveModStatus>;
    /// Emitted when the host delivers an incoming deep-link URL at runtime.
    #[event]
    fn url_received(&self, url: String);
}
