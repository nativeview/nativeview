//! Native View Companion Shell: canonical URI router, [`CompanionController`], binary
//! `nativeview-storage` recents & origin store, declarative `nativeview-view` + `nativeview-ui`
//! Launcher and host-isolated Dev Sheet apps, and the `nv_companion_*` C ABI.
//!
//! **Rust-only crate:** `nativeview-companion` is the Rust state machine, `view!` UI, and
//! shell-specific C ABI for the Native View Companion Shell application; it does not ship
//! standalone Swift, Kotlin, Dart, C++, or TypeScript app SDKs. For embedding Native View
//! surfaces or calling multi-language modules, see
//! [Language SDKs](https://nativeview.org/docs/sdks) and
//! [Live Pairing](https://nativeview.org/docs/guides/live-pairing).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

/// Panic-contained `nv_companion_*` C ABI for native OS Companion shells.
pub mod c_api;
/// Companion Shell state machine, surface switching, telemetry snapshots, and permission control.
pub mod controller;
/// Binary `NvCodec`-encoded persistence for recent apps, dev pair sessions, and visited origins.
pub mod storage;
/// Declarative `nativeview-view` + `nativeview-ui` Launcher, QR scanner, Permissions Inspector,
/// Dev Sheet, and host-owned Error Recovery UI.
pub mod ui;
/// Single canonical parser for `nv://pair`, `nv://open`, `nv://home`, and HTTPS Universal Links.
pub mod uri;

pub use controller::{
    ActiveGuestInfo, ActivePairInfo, CompanionCommand, CompanionConfig, CompanionController,
    CompanionError, CompanionMode, DevSheetSnapshot, OriginInspectorItem, RecoveryErrorInfo,
};
pub use storage::{
    dir_size_bytes, format_byte_size, trust_tier_from_u8, trust_tier_to_u8, CompanionStore,
    OriginRecord, RecentAppEntry, RecentPairEntry, MAX_KNOWN_ORIGINS, MAX_RECENT_APPS,
    MAX_RECENT_PAIRS,
};
pub use ui::{
    create_dev_sheet_app, create_error_recovery_app, create_launcher_app, handle_scanned_barcode,
    FeaturedItem, FEATURED_SHOWCASE,
};
pub use uri::{
    classify_uri_scheme, format_open_deep_link, percent_decode_utf8, CompanionUri, UriError,
    UriSchemeKind, MAX_COMPANION_URI_BYTES,
};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme_doctest {}
