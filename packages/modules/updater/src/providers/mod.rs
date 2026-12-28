//! Built-in [`UpdateProvider`](crate::spi::UpdateProvider) implementations:
//! - [`NvManifestProvider`]: NativeView Ed25519-signed `latest.json` and `ota-manifest.json`
//! - [`TauriJsonProvider`]: Tauri / `cargo-packager-updater` `latest.json` adapter
//! - [`SparkleAppcastProvider`]: Sparkle 2 `appcast.xml` RSS feed adapter

pub mod manifest;
pub mod sparkle;
pub mod store;
pub mod tauri;

pub use manifest::{NvManifestMode, NvManifestProvider, SignedEnvelope, parse_signed_envelope};
pub use sparkle::{SparkleAppcastProvider, SparkleEnclosure, SparkleItem, parse_appcast_xml};
pub use store::{ForceStoreProbeFn, PlatformStoreProvider, StoreProbeFn, is_store_origin};
pub use tauri::{
    ParsedTauriSignature, TauriJsonProvider, TauriManifest, TauriPlatformEntry,
    parse_tauri_manifest, parse_tauri_or_minisign_signature, sign_minisign_prehashed_from_seed,
    verify_tauri_or_minisign_signature,
};

pub(super) fn check_manifest_feed(
    fetcher: &dyn crate::spi::FeedFetcher,
    endpoint_url: &str,
    eval: impl FnOnce(&[u8]) -> Result<Option<crate::spec::UpdateInfo>, crate::error::UpdaterError>,
) -> Result<Option<crate::spec::UpdateInfo>, crate::error::UpdaterError> {
    crate::crypto::validate_update_url("endpoint_url", endpoint_url)?;
    let raw = fetcher.fetch_bytes(endpoint_url, crate::policy::MAX_MANIFEST_BYTES as usize)?;
    eval(&raw)
}
