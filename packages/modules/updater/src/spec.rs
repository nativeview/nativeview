//! Single-source Direct-FFI specification for the `updater` capability module.

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "updater")]
pub mod ffi {
    /// Format of the primary update payload advertised by the manifest or inferred from the URL.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PayloadFormat {
        /// Direct native executable binary (ELF, Mach-O, PE) or raw WASM module.
        RawBinary = 0,
        /// Zstandard-compressed tar archive (`.tar.zst`).
        TarZst = 1,
        /// ZIP archive (`.zip`).
        Zip = 2,
        /// Linux standalone AppImage executable (`.AppImage`).
        AppImage = 3,
        /// macOS disk image installer (`.dmg`).
        Dmg = 4,
        /// macOS installer package (`.pkg`).
        Pkg = 5,
        /// Windows MSIX / AppInstaller package (`.msix`, `.msixbundle`, `.appinstaller`).
        Msix = 6,
        /// Debian/Ubuntu package (`.deb`).
        Deb = 7,
        /// RPM package (`.rpm`).
        Rpm = 8,
        /// Windows installer executable (`.msi`, NSIS/Inno setup `.exe`).
        ExeInstaller = 9,
        /// Unrecognized or unspecified payload format.
        Unknown = 10,
    }

    /// Classification of an available update delivery mechanism.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum UpdateKind {
        /// Signed WASM + static `NVAM0001` asset over-the-air bundle.
        Ota = 0,
        /// Full native application installer or bundle archive.
        NativeFull = 1,
        /// Binary `.nvdelta` zstd patch targeting the installed native version.
        NativeDelta = 2,
        /// Native update delegated to a platform store (App Store, Google Play, Microsoft Store).
        StoreNative = 3,
        /// Browser Service Worker / PWA manifest update.
        WebServiceWorker = 4,
        /// Update managed by an external package manager (Homebrew, Flatpak, Snap, WinGet, Scoop).
        ExternalManaged = 5,
    }

    /// Current lifecycle phase of the updater state machine.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum UpdatePhase {
        /// No update activity is in progress.
        Idle = 0,
        /// Querying update providers for newer releases.
        Checking = 1,
        /// A newer verified update is available to download or apply.
        Available = 2,
        /// Downloading or reconstructing an update payload.
        Downloading = 3,
        /// Verifying cryptographic signatures, digests, and compliance rules.
        Verifying = 4,
        /// Update payload is verified and staged, ready to apply.
        ReadyToApply = 5,
        /// Actively swapping or installing the staged update.
        Applying = 6,
        /// Update is staged for activation on the next application restart.
        RestartRequired = 7,
        /// Installed version is already up to date.
        UpToDate = 8,
        /// A previous pending slot failed health verification and was rolled back.
        RolledBack = 9,
        /// The last update operation failed.
        Failed = 10,
    }

    /// Strategy used when applying a staged update.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum ApplyMode {
        /// Apply and restart/relaunch immediately.
        Immediate = 0,
        /// Stage the update so it activates cleanly on the next launch.
        OnNextRestart = 1,
        /// Live in-process WASM + asset hot-swap without restarting the host process.
        HotSwap = 2,
        /// Present the platform store update UI sheet.
        StoreSheet = 3,
    }

    /// Detected installation origin of the running application.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum InstallOrigin {
        /// Direct standalone installation (DMG/PKG, portable ZIP/EXE, standalone binary).
        Standalone = 0,
        /// Installed from the Mac App Store (`_MASReceipt/receipt`).
        MacAppStore = 1,
        /// Installed from the iOS App Store.
        IosAppStore = 2,
        /// Installed from Google Play.
        GooglePlay = 3,
        /// Installed from the Microsoft Store (MSIX package identity).
        MicrosoftStore = 4,
        /// Sideloaded MSIX / AppInstaller package outside Microsoft Store.
        MsixSideload = 5,
        /// Managed by Homebrew Caskroom on macOS.
        Homebrew = 6,
        /// Running under macOS Gatekeeper App Translocation (read-only randomized path).
        AppTranslocation = 7,
        /// Managed by Windows Package Manager (`winget`).
        WinGet = 8,
        /// Managed by Scoop on Windows.
        Scoop = 9,
        /// Running inside a Linux Flatpak sandbox (`/.flatpak-info`).
        Flatpak = 10,
        /// Running inside a Linux Snap package (`$SNAP`).
        Snap = 11,
        /// Running as a Linux AppImage (`$APPIMAGE`).
        AppImage = 12,
        /// Managed by an OS system package manager (`/usr`, dpkg, rpm, pacman).
        SystemPackageManager = 13,
        /// Running as a browser web application / PWA.
        WebPwa = 14,
        /// Installation origin could not be determined.
        Unknown = 15,
    }

    /// Parameters controlling an update check request.
    #[nv_hybrid_struct]
    pub struct UpdateCheckOptions {
        /// Optional release channel override (e.g. `"stable"`, `"beta"`).
        pub channel: Option<String>,
        /// Bypass `MIN_CHECK_INTERVAL_MS` cooldown when `true`.
        pub force: bool,
        /// Include signed WASM + asset OTA updates in provider evaluation.
        pub include_ota: bool,
        /// Include native binary / store updates in provider evaluation.
        pub include_native: bool,
        /// Allow SemVer pre-release candidates during version comparison.
        pub allow_prerelease: bool,
    }

    /// Metadata describing a discovered and verified update candidate.
    #[nv_hybrid_struct]
    pub struct UpdateInfo {
        /// Stable identifier for this update candidate (used in `download` / `apply`).
        pub update_id: String,
        /// Delivery mechanism for this update.
        pub kind: UpdateKind,
        /// Semantic version string (e.g. `"2.1.0"`).
        pub version: String,
        /// Monotonic anti-downgrade sequence number.
        pub sequence: u64,
        /// Optional human-readable release notes.
        pub release_notes: Option<String>,
        /// Optional Unix epoch timestamp in seconds when published.
        pub published_at_unix_s: Option<u64>,
        /// Full payload download size in bytes.
        pub download_size_bytes: u64,
        /// Optional `.nvdelta` patch size in bytes when a delta applies to the active build.
        pub delta_size_bytes: Option<u64>,
        /// Whether this release is marked mandatory by the publisher.
        pub mandatory: bool,
        /// Expected lowercase hex SHA-256 digest of the full target payload.
        pub sha256_hex: String,
        /// Primary download URL (or store identifier URI for `StoreNative`).
        pub download_url: String,
        /// Optional `.nvdelta` patch download URL.
        pub delta_url: Option<String>,
        /// Optional lowercase hex SHA-256 digest of the `.nvdelta` patch file.
        pub delta_sha256_hex: Option<String>,
        /// Optional provider signature for the primary download payload (e.g. Sparkle Ed25519 or Tauri Minisign).
        pub signature: Option<String>,
        /// Optional provider signature for the delta payload (e.g. Sparkle `<sparkle:deltas>` Ed25519).
        pub delta_signature: Option<String>,
        /// Optional OTA static asset bundle download URL preserved from `OtaManifest`.
        pub assets_url: Option<String>,
        /// Optional expected lowercase hex SHA-256 digest of the OTA static asset bundle.
        pub assets_sha256_hex: Option<String>,
        /// Identifier of the `UpdateProvider` that discovered this candidate.
        pub provider_id: String,
        /// Typed payload format parsed from the manifest `format` field or inferred from `download_url`.
        pub format: PayloadFormat,
    }

    /// Throttled download/verification progress snapshot emitted via `update_progress`.
    #[nv_hybrid_struct]
    pub struct UpdateProgress {
        /// Identifier of the update being staged.
        pub update_id: String,
        /// Current staging phase (`Downloading` or `Verifying`).
        pub phase: UpdatePhase,
        /// Cumulative bytes downloaded so far.
        pub bytes_downloaded: u64,
        /// Expected total bytes when known.
        pub total_bytes: Option<u64>,
        /// Whether the transfer is fetching a `.nvdelta` patch rather than a full archive.
        pub is_delta: bool,
    }

    /// Snapshot of the currently active OTA / native slot state.
    #[nv_hybrid_struct]
    pub struct ActiveSlotInfo {
        /// Active slot identifier (`"embedded"`, `"a"`, or `"b"`).
        pub slot_name: String,
        /// Active bundle/release semantic version.
        pub version: String,
        /// Active monotonic release sequence number.
        pub sequence: u64,
        /// Whether the active slot has passed health verification (`mark_healthy`).
        pub healthy: bool,
        /// Boot attempt counter for the pending slot.
        pub boot_attempts: u32,
        /// Optional pending slot staged for verification (`"a"` or `"b"`).
        pub pending_slot: Option<String>,
        /// Native host binary version string.
        pub native_version: String,
    }

    /// Lifecycle state snapshot emitted via `update_state_changed` and returned by `current_state`.
    #[nv_hybrid_struct]
    pub struct UpdateStateEvent {
        /// Current updater phase.
        pub phase: UpdatePhase,
        /// Detected installation origin of the host application.
        pub origin: InstallOrigin,
        /// Current active slot information.
        pub active_slot: ActiveSlotInfo,
        /// Currently discovered or staged update candidate, if any.
        pub available: Option<UpdateInfo>,
        /// Diagnostic error message when `phase` is `Failed` or `RolledBack`.
        pub error_message: Option<String>,
    }

    /// Self-update and signed WASM/asset OTA Direct-FFI capability module.
    #[nv_hybrid_module(name = "Updater", binding = "direct", impl = "rust")]
    pub trait UpdaterSpec {
        /// Returns the current updater phase, install origin, active slot info, and available candidate.
        fn current_state(&self) -> Result<UpdateStateEvent, NvModStatus>;

        /// Queries registered providers for an applicable update candidate.
        async fn check(&self, options: UpdateCheckOptions) -> Result<Option<UpdateInfo>, NvModStatus>;

        /// Downloads, reconstructs (if delta), verifies, and stages `update_id`, returning the staged path/handle.
        async fn download(&self, update_id: String) -> Result<String, NvModStatus>;

        /// Requests cooperative cancellation of an active download for `update_id`.
        fn cancel_download(&self, update_id: String) -> Result<(), NvModStatus>;

        /// Applies a previously staged `update_id` according to `mode`.
        async fn apply(
            &self,
            update_id: String,
            mode: ApplyMode,
        ) -> Result<UpdateStateEvent, NvModStatus>;

        /// Promotes the currently booted pending slot to healthy and clears crash-rollback counters.
        fn mark_healthy(&self) -> Result<ActiveSlotInfo, NvModStatus>;

        /// Explicitly rolls back to the previous known-good slot or embedded bundle.
        fn rollback(&self, reason: Option<String>) -> Result<ActiveSlotInfo, NvModStatus>;

        /// Emitted periodically during download/verification, throttled by `UPDATER_POLICY`.
        #[event]
        fn update_progress(
            &self,
            /// Throttled update progress snapshot.
            progress: UpdateProgress,
        );

        /// Emitted whenever the updater transitions lifecycle state.
        #[event]
        fn update_state_changed(
            &self,
            /// Updated lifecycle state snapshot.
            event: UpdateStateEvent,
        );

        /// Emitted when a pending slot is rolled back due to failed health checks or explicit rollback.
        #[event]
        fn slot_rolled_back(
            &self,
            /// Slot state active after rollback completed.
            slot: ActiveSlotInfo,
            /// Human-readable reason explaining why rollback occurred.
            reason: String,
        );
    }
}

pub use ffi::*;
