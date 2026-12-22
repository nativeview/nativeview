//! Lucide shell icons (`assets/icons/*.svg`) baked into static pictures at compile time.

use nativeview_svg::SvgPicture;
use nativeview_svg_macros::svg_picture;

/// Magnifier (search trigger, filter input).
pub const SEARCH: SvgPicture = svg_picture!("assets/icons/search.svg");
/// Disclosure chevron (rotated 90° when expanded).
pub const CHEVRON_RIGHT: SvgPicture = svg_picture!("assets/icons/chevron-right.svg");
/// Light theme.
pub const SUN: SvgPicture = svg_picture!("assets/icons/sun.svg");
/// Dark theme.
pub const MOON: SvgPicture = svg_picture!("assets/icons/moon.svg");
/// Follow-the-system theme.
pub const MONITOR: SvgPicture = svg_picture!("assets/icons/monitor.svg");
/// Mobile navigation drawer toggle.
pub const MENU: SvgPicture = svg_picture!("assets/icons/menu.svg");
/// Desktop sidebar collapse toggle.
pub const PANEL_LEFT: SvgPicture = svg_picture!("assets/icons/panel-left.svg");
/// Previous page.
pub const ARROW_LEFT: SvgPicture = svg_picture!("assets/icons/arrow-left.svg");
/// Next page.
pub const ARROW_RIGHT: SvgPicture = svg_picture!("assets/icons/arrow-right.svg");
/// Repository link.
pub const GITHUB: SvgPicture = svg_picture!("assets/icons/github.svg");
/// "Edit this page" link.
pub const PENCIL: SvgPicture = svg_picture!("assets/icons/pencil.svg");
/// Clear a query.
pub const X: SvgPicture = svg_picture!("assets/icons/x.svg");
/// Enter key hint.
pub const ENTER: SvgPicture = svg_picture!("assets/icons/corner-down-left.svg");
/// Page search result.
pub const PAGE: SvgPicture = svg_picture!("assets/icons/file-text.svg");
/// Workbench controls.
pub const SLIDERS: SvgPicture = svg_picture!("assets/icons/sliders-horizontal.svg");
/// Copy to clipboard.
pub const COPY: SvgPicture = svg_picture!("assets/icons/copy.svg");
/// Copied confirmation.
pub const CHECK: SvgPicture = svg_picture!("assets/icons/check.svg");
/// SDK language menu.
pub const CODE: SvgPicture = svg_picture!("assets/icons/code.svg");
/// Menu disclosure.
pub const CHEVRON_DOWN: SvgPicture = svg_picture!("assets/icons/chevron-down.svg");
/// Open the page on another device.
pub const SMARTPHONE: SvgPicture = svg_picture!("assets/icons/smartphone.svg");
/// API reference link.
pub const BOOK_OPEN: SvgPicture = svg_picture!("assets/icons/book-open.svg");
/// Heading / section search result.
pub const HASH: SvgPicture = svg_picture!("assets/icons/hash.svg");
/// Heading anchor link icon.
pub const LINK: SvgPicture = svg_picture!("assets/icons/link.svg");
