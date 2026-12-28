//! Dynamic OS font registration, pure-Rust OpenType/TrueType metadata inspection, and
//! build-time Google Fonts / local font subsetting & CSS/manifest helpers.

pub mod inspector;
pub mod memory;
pub mod spec;
pub mod web_pack_helper;

pub use inspector::{
    FontInspectError, detect_font_format, inspect_font, inspect_font_face,
    validate_font_container,
};
pub use memory::MemoryFonts;
pub use spec::*;
pub use web_pack_helper::{
    FontDisplayPolicy, FontManifest, FontManifestEntry, GoogleFontFaceRule, GoogleFontRequest,
    UNICODE_RANGE_ASCII, UNICODE_RANGE_CYRILLIC, UNICODE_RANGE_GREEK, UNICODE_RANGE_LATIN,
    UNICODE_RANGE_LATIN_EXT, UnicodeCodepointRange, filter_rules_for_text,
    parse_google_fonts_css, parse_unicode_range_list, unicode_range_for_text,
};
