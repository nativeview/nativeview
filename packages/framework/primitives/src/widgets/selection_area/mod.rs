//! Cross-platform, cross-paragraph [`SelectionArea`] primitive, [`SelectionController`] state
//! machine, and composable canvas [`FindInPageController`].
//!
//! Enables drag/keyboard selection across multiple `Text` paragraphs (honoring
//! `user_select: none / all / text`), word-boundary double-click, paragraph triple-click, touch
//! handle dragging, `Shift+Arrow` extension, `Cmd/Ctrl+A` select-all, `Escape` clear/dismiss,
//! `Cmd/Ctrl+C` clipboard copy, and zero-allocation find-in-page across Web, Skia, Apple,
//! Android/Compose, GTK4, Qt 6, Windows, Flutter, and Headless.

mod controller;
mod find_in_page;
mod motion;
#[cfg(feature = "overlays")]
pub(crate) mod range_reveal;
mod view;

#[cfg(test)]
mod tests;

pub use controller::{
    DragGranularity, SelectableParagraph, SelectionController, SelectionPoint, SelectionRange,
};
pub use find_in_page::{FindInPageController, FindMatch, FindScrollTarget};
pub use view::{
    ClipboardExchangeHandle, FindInPageHandle, SelectionArea, SelectionHandle,
    provide_clipboard_exchange, use_clipboard_exchange, use_find_in_page, use_selection_controller,
};
