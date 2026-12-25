//! Single-source updater and OTA limits (`UPDATER_POLICY`) shared across Rust core and
//! generated host bindings (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Cross-platform updater and signed OTA bounds (`nativeview_updater::policy`).
    pub policy UPDATER_POLICY = "updater" in PolicyHome::Module("updater"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/updater/cxx/include/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/updater/web/js/",
        },
    ];
    /// Maximum update or OTA manifest size in bytes (`256 KiB`).
    pub const MAX_MANIFEST_BYTES: u32 = 256 * 1024;
    /// Maximum OTA WASM guest module size in bytes (`32 MiB`).
    pub const MAX_WASM_BYTES: u32 = 32 * 1024 * 1024;
    /// Maximum total OTA asset pack payload size in bytes (`64 MiB`).
    pub const MAX_OTA_ASSET_BYTES: u32 = 64 * 1024 * 1024;
    /// Maximum persisted `state.json` size in bytes (`64 KiB`).
    pub const MAX_STATE_FILE_BYTES: u32 = 64 * 1024;
    /// Maximum failed boot attempts before automatic rollback and blacklisting (`2`).
    pub const MAX_BOOT_ATTEMPTS: u32 = 2;
    /// Bounded ring capacity of blacklisted release identifiers (`16`).
    pub const MAX_BLACKLIST_ENTRIES: u32 = 16;
    /// Minimum wall-clock interval in milliseconds between `update_progress` events (`100`).
    pub const PROGRESS_MIN_INTERVAL_MS: u32 = 100;
    /// Minimum byte delta between `update_progress` events when interval has not elapsed (`64 KiB`).
    pub const PROGRESS_MIN_BYTES_DELTA: u32 = 65_536;
    /// Default startup health-check watchdog timeout in milliseconds (`15_000`).
    pub const DEFAULT_HEALTH_WATCHDOG_MS: u32 = 15_000;
    /// Minimum wall-clock interval in milliseconds between automatic update checks (`60_000`).
    pub const MIN_CHECK_INTERVAL_MS: u32 = 60_000;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updater_policy_metadata_and_bounds() {
        assert_eq!(UPDATER_POLICY.family, "updater");
        assert_eq!(UPDATER_POLICY.home, PolicyHome::Module("updater"));
        assert_eq!(MAX_MANIFEST_BYTES, 256 * 1024);
        assert_eq!(MAX_WASM_BYTES, 32 * 1024 * 1024);
        assert_eq!(MAX_OTA_ASSET_BYTES, 64 * 1024 * 1024);
        assert_eq!(MAX_STATE_FILE_BYTES, 64 * 1024);
        assert_eq!(MAX_BOOT_ATTEMPTS, 2);
        assert_eq!(MAX_BLACKLIST_ENTRIES, 16);
        assert_eq!(PROGRESS_MIN_INTERVAL_MS, 100);
        assert_eq!(PROGRESS_MIN_BYTES_DELTA, 65_536);
        assert_eq!(DEFAULT_HEALTH_WATCHDOG_MS, 15_000);
        assert_eq!(MIN_CHECK_INTERVAL_MS, 60_000);
    }
}
