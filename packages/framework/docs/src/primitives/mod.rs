//! Composable, domain-neutral docs primitives: zoom navigation ([`ZoomNodeExt`]), layered
//! surfaces and span grids ([`SurfaceCard`], [`SpanGrid`]), tab switching ([`TabView`],
//! [`FilterBar`]), anchored overlays ([`Popover`]), live stages ([`InteractiveStage`],
//! [`SplitStageLayout`]), playground panels ([`DemoPanel`]), device handoff ([`DeviceHandoffQr`]), SDK-language switching
//! ([`LangTabs`], [`LanguageMenu`]), module pages ([`PageModule`]), and crate API docs
//! ([`CrateDocSource`]).

pub mod crate_doc;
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

pub use crate_doc::{CrateDoc, CrateDocSource, CrateItemDoc, CrateItemGroup};
pub use demo::{demo_action, demo_choice, demo_toggle, DemoPanel, DemoStat};
pub use lang::{select_language, LangTabs, LanguageMenu, LANG_TABS_TAG};
pub use module::{module_zoom_key, page_module, PageModule};
pub use platform_showcase::{PlatformShowcase, ShowcaseTab, PLATFORM_SHOWCASE_TAG};
pub use popover::{Popover, PopoverPlacement};
pub use qr::{active_public_url, companion_open_url, DeviceHandoffQr, QrCodeView, QrMatrix};
pub use stage::{page_stage, InteractiveStage, SplitStageLayout, STAGE_SPLIT_MIN_PX, STAGE_WIDTH};
pub use surface::{SpanGrid, SpanItem, SurfaceCard};
pub use tabs::{FilterBar, TabIndicator, TabItem, TabView};
pub use zoom::{try_use_zoom_handoff, zoom_part_id, DocsLinkExt, ZoomHandoff, ZoomNodeExt, ZOOM_LAYOUT_GROUP};
