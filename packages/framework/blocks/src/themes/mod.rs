//! Installable OKLCH theme packs shipped by `nativeview-blocks`.

pub mod emerald;
pub mod rose;
pub mod shadcn_zinc;

pub use emerald::{emerald_preset_code, EmeraldThemeProvider};
pub use rose::{rose_preset_code, RoseThemeProvider};
pub use shadcn_zinc::{shadcn_zinc_preset_code, ShadcnZincThemeProvider};
