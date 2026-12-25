//! Built-in [`UpdateProvider`](crate::spi::UpdateProvider) implementations:
//! - [`NvManifestProvider`]: NativeView Ed25519-signed `latest.json` and `ota-manifest.json`
//! - [`TauriJsonProvider`]: Tauri / `cargo-packager-updater` `latest.json` adapter
//! - [`SparkleAppcastProvider`]: Sparkle 2 `appcast.xml` RSS feed adapter

pub mod manifest;
pub mod sparkle;
pub mod tauri;

pub use manifest::{NvManifestMode, NvManifestProvider, SignedEnvelope, parse_signed_envelope};
pub use sparkle::{SparkleAppcastProvider, SparkleEnclosure, SparkleItem, parse_appcast_xml};
pub use tauri::{TauriJsonProvider, TauriManifest, TauriPlatformEntry, parse_tauri_manifest};
