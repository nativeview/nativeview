//! Composable, domain-neutral docs primitives: zoom navigation ([`ZoomNodeExt`]), layered
//! surfaces and span grids ([`SurfaceCard`], [`SpanGrid`]), tab switching ([`TabView`],
//! [`FilterBar`]), anchored overlays ([`Popover`]), live stages ([`InteractiveStage`],
//! [`SplitStageLayout`]), playground panels ([`DemoPanel`]), device handoff ([`DeviceHandoffQr`]), SDK-language switching
//! ([`LangTabs`], [`LanguageMenu`]), module pages ([`PageModule`]), and crate API docs
//! ([`CrateDocSource`]).

pub mod rustdoc;
pub mod demo;
pub mod lang;
pub mod module;
pub mod platform_showcase;
pub mod popover;
pub mod qr;
pub(crate) mod search_field;
pub mod stage;
pub mod surface;
pub mod tabs;
pub mod zoom;

pub use rustdoc::{CrateDoc, CrateDocSource, CrateItemDoc, CrateItemGroup};
pub use demo::{demo_action, demo_choice, demo_toggle, DemoPanel, DemoStat};
pub use lang::{
    lang_only_matches, parse_lang_only_list, select_language, LangOnly, LangTabs, LanguageMenu,
    LANG_ONLY_TAG, LANG_TABS_TAG,
};
pub use module::{module_zoom_key, page_module, PageModule};
pub use platform_showcase::{PlatformShowcase, ShowcaseTab, PLATFORM_SHOWCASE_TAG};
pub use popover::{Popover, PopoverPlacement};
pub use qr::{active_public_url, companion_open_url, DeviceHandoffQr, QrCodeView, QrMatrix};
pub use stage::{page_stage, InteractiveStage, SplitStageLayout, STAGE_SPLIT_MIN_PX, STAGE_WIDTH};
pub use surface::{SpanGrid, SpanItem, SurfaceCard};
pub use tabs::{FilterBar, TabIndicator, TabItem, TabView};
pub use zoom::{try_use_zoom_handoff, zoom_part_id, DocsLinkExt, ZoomHandoff, ZoomNodeExt, ZOOM_LAYOUT_GROUP};

/// Lowercase ASCII `[a-z0-9-]` id segment of `label` (runs of other characters become one `-`,
/// trimmed at both ends), for DOM / test ids derived from visible labels.
pub(crate) fn id_segment(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}
