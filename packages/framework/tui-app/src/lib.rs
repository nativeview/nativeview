//! Runs Native View Engine apps in a terminal: raw mode and its restoration, the frame loop over
//! [`TuiBackend`], keyboard, mouse and paste input, the clipboard (OSC 52), the window title,
//! light and dark mode, suspend and resume, and hot reload.
//!
//! An app calls `nativeview::tui::run_reactive_app`, which registers all standard controls and
//! ends up here. Use this crate directly to register other table systems.
//!
//! ## Quick Start
//!
//! ```toml
//! [dependencies]
//! nativeview-tui-app = "0.1"
//! nativeview-view = "0.1"
//! ```
//!
//! [`snapshot`] draws one frame without a terminal; [`run`] takes the same arguments without the
//! size and stays until the app quits:
//!
//! ```rust
//! use nativeview_tui_app::{snapshot, TuiAppOptions, TuiAppSource, TuiSystems};
//! use nativeview_view::Text;
//!
//! // Text and boxes need no table system. Register the `register_on` of a control's crate here.
//! let systems = TuiSystems { register: |_backend| {}, set_wake: |_wake| {} };
//! let app = TuiAppSource::from_view(|| Text("Hello, terminal"));
//! let frame = snapshot(app, &TuiAppOptions::default(), systems, 20, 1)?;
//! assert_eq!(frame.text.trim_end(), "Hello, terminal");
//! # Ok::<(), String>(())
//! ```
//!
//! ## Screen readers
//!
//! Run `nativeview-tui-shell --screen-reader` or set `NV_TUI_SCREEN_READER=1` to append plain text to the terminal. The first frame lists exposed labels and roles in document order. Later frames announce changed lines, focus and live regions. Normal keyboard navigation still works. Terminal queries, mouse reporting, clipboard escapes and screen switching stay off.
//!
//! `TERM=dumb` selects this mode automatically. Set `NV_TUI_SCREEN_READER=0` to use the grid. In an embedded app, set `TuiAppOptions.screen_reader` to `ScreenReaderMode::Linear`, `Grid` or `Auto`. Headless snapshots use the grid by default. Explicit linear snapshots return a transcript and no SVG.

mod clipboard;
mod dispatch;
mod host;
mod scene;
mod session;
#[cfg(test)]
mod dylib_tests;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use nativeview_abi::{ColorScheme, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_tui::{ScreenMode, TuiBackend};
use nativeview_view::View;

pub use nativeview_backend_tui::ScreenReaderMode;
pub use session::TuiSnapshot;

/// Where the app to show comes from.
pub enum TuiAppSource {
    /// An app of this binary, built once the terminal is ready.
    InProcess(Box<dyn FnOnce() -> ReactiveRuntimeApp>),
    /// A compiled app library, reloaded when `nv dev` rebuilds it.
    Dylib(PathBuf),
}

impl TuiAppSource {
    /// An app from its root view.
    pub fn from_view<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Self {
        Self::InProcess(Box::new(move || {
            ReactiveRuntimeApp::from_view(SurfaceId::ROOT, root)
        }))
    }
}

/// Wakes the frame loop from any thread.
pub type ContentWake = Arc<dyn Fn() + Send + Sync>;

/// The table systems a terminal session draws controls with.
#[derive(Clone, Copy)]
pub struct TuiSystems {
    /// Registers them on the backend of the session.
    pub register: fn(&mut TuiBackend),
    /// Installs what they call when content that loads in the background has arrived; `None` when
    /// the session ends.
    pub set_wake: fn(Option<ContentWake>),
}

/// How an app runs in the terminal.
#[derive(Debug, Clone, Default)]
pub struct TuiAppOptions {
    /// The window title until the app sets one.
    pub title: Option<String>,
    /// Pins light or dark mode. `None` follows the terminal.
    pub color_scheme: Option<ColorScheme>,
    /// The whole screen, or rows within the scrollback.
    pub screen_mode: ScreenMode,
    /// Interactive output mode. Headless snapshots use linear text only when explicitly selected.
    pub screen_reader: ScreenReaderMode,
    /// The `nv dev` server to take hot reloads from.
    pub ws_url: Option<String>,
    /// Launch props of an app library.
    pub props: Vec<(String, String)>,
}

/// Runs `source` in the terminal of this process until it quits, and restores the terminal.
///
/// # Errors
///
/// When the process has no terminal, the app library does not load, or a frame does not commit.
pub fn run(source: TuiAppSource, options: TuiAppOptions, systems: TuiSystems) -> Result<(), String> {
    session::run(source, options, systems)
}

/// Draws one frame of `source` without a terminal, at `cols` by `rows` cells. Without a pinned
/// color scheme it is dark.
///
/// # Errors
///
/// When the app library does not load or the frame does not commit.
pub fn snapshot(
    source: TuiAppSource,
    options: &TuiAppOptions,
    systems: TuiSystems,
    cols: u16,
    rows: u16,
) -> Result<TuiSnapshot, String> {
    session::snapshot(source, options, systems, cols, rows)
}
