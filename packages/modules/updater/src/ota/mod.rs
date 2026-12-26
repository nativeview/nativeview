//! Signed WASM + static asset OTA engine (`applier`, `manifest`, `compliance`, `slots`, `hot_swap`, `boot_c_api`).

pub mod applier;
mod boot;
pub mod boot_c_api;
pub mod compliance;
pub mod hot_swap;
pub mod manifest;
pub mod slots;
pub mod state;
mod verify;

pub use applier::OtaSlotApplier;
pub use compliance::{
    BANNED_NATIVE_EXTENSIONS, detect_native_binary_magic, validate_ota_asset,
    validate_ota_rel_path, validate_ota_wasm,
};
pub use hot_swap::{HotSwapGuestHooks, HotSwapResult, OtaHotSwapCoordinator, OtaSlotAssetSource};
pub use manifest::{OtaManifest, parse_and_verify_ota_payload, parse_signed_ota_manifest};
pub use slots::{BootToken, OtaSlotManager, ResolvedBootSlot, SlotId, SlotMetadata, SlotState};
