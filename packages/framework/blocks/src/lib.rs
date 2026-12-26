//! Compiled starter blocks, reactive hooks, OKLCH theme packs, and motion/visual effects
//! built directly on `nativeview-ui`, `nativeview-primitives`, and `nativeview-motion`.
//!
//! Every item in this crate compiles and is tested against `nativeview-ui`'s live component API,
//! serving as both a directly importable crate and the single source of truth for `nv add`
//! (`source-catalog` feature).
//!
//! ## Catalog
//!
//! - **Blocks** (`blocks::*`): `AuthCard`, `SidebarShell`, `SettingsPanel`, `DashboardShell`,
//!   `DataTableView`, `AiChatThread`, `FileDropzone`, `CommandDialog`, `PricingCard`.
//! - **Hooks** (`hooks::*`): `use_debounce` (`DebouncedState`), `use_media_query`
//!   (`MediaBreakpoint`, `use_size_class`, `use_prefers_reduced_motion`,
//!   `use_media_query_for_width`).
//! - **Theme packs** (`themes::*`): `ShadcnZincThemeProvider`, `RoseThemeProvider`,
//!   `EmeraldThemeProvider`, and their portable `nv1:` preset codes.
//! - **Effects** (`effects::*`): `NumberTicker`, `AnimatedTabsPill`, `Marquee`,
//!   `BentoGrid` / `BentoTile`, `ShimmerButton`, `SpotlightCard`.
//!
//! ## Usage
//!
//! Depend on `nativeview-blocks` directly or copy any item into your app's `src/ui/` via
//! `nv add <name>` (for example `nv add auth-card`, `nv add use-debounce`, `nv add number-ticker`).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

#[cfg(feature = "components")]
pub mod blocks;
#[cfg(feature = "components")]
pub mod effects;
#[cfg(feature = "components")]
pub mod hooks;
#[cfg(feature = "source-catalog")]
pub mod source;
#[cfg(feature = "components")]
pub mod themes;
