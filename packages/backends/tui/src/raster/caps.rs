//! Terminal capability detection, protocol selection, configuration, and statistics for
//! [`super::PixelPresenter`].

use crate::color::{contains_ascii_ci, ColorDepth};
use crate::terminal::probe::TerminalCaps;

use super::blocks::RasterFallback;
use super::sixel::sixel_supported_by_build;

/// Active terminal pixel presentation protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RasterProtocol {
    /// Kitty graphics protocol (`U=1` Unicode placeholders) using local POSIX shm (`t=s`).
    KittyShm,
    /// Kitty graphics protocol (`U=1` Unicode placeholders) using zlib-compressed chunks (`t=d,o=z`).
    KittyDirect,
    /// iTerm2 inline graphics (`OSC 1337`).
    Iterm2,
    /// Sixel graphics (`DCS q`, requires Cargo feature `sixel`).
    Sixel,
    /// Pure-Unicode sub-cell block rendering (zero external dependencies, universal).
    Unicode(RasterFallback),
}

impl Default for RasterProtocol {
    #[inline]
    fn default() -> Self {
        Self::Unicode(RasterFallback::HalfBlock)
    }
}

impl RasterProtocol {
    /// Stable numeric discriminant for [`super::UploadKey::protocol_tag`].
    #[inline]
    pub const fn key_tag(self) -> u8 {
        match self {
            Self::KittyShm => 1,
            Self::KittyDirect => 2,
            Self::Iterm2 => 3,
            Self::Sixel => 4,
            Self::Unicode(f) => f.key_tag(),
        }
    }

    /// Returns `true` when this protocol uses Kitty `U=1` placeholders.
    #[inline]
    pub const fn is_kitty(self) -> bool {
        matches!(self, Self::KittyShm | Self::KittyDirect)
    }
}

/// Probed terminal + environment capabilities governing automatic [`RasterProtocol`] choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RasterCaps {
    /// Color depth detected for the terminal.
    pub color_depth: ColorDepth,
    /// Terminal replied `OK` to the Kitty `a=q` 1×1 graphics query.
    pub kitty_graphics: bool,
    /// Terminal advertises Sixel via DA1 parameter `4`.
    pub sixel: bool,
    /// Physical cell pixel dimensions `(width, height)` reported by `CSI 16 t`, if available.
    pub cell_pixels: Option<(u16, u16)>,
    /// Terminal version banner reported by `XTVERSION`, if available.
    pub xtversion: Option<String>,
    /// `TERM_PROGRAM` environment variable, if set.
    pub term_program: Option<String>,
    /// `TERM` environment variable, if set.
    pub term: Option<String>,
    /// Whether running over SSH (`SSH_CONNECTION` or `SSH_TTY` set).
    pub is_ssh: bool,
    /// Whether running inside `tmux` (`TMUX` set).
    pub in_tmux: bool,
    /// Whether `KITTY_WINDOW_ID` is set.
    pub has_kitty_env: bool,
    /// Whether `WT_SESSION` (Windows Terminal) is set.
    pub has_wt_env: bool,
}

impl Default for RasterCaps {
    fn default() -> Self {
        Self {
            color_depth: ColorDepth::TrueColor,
            kitty_graphics: false,
            sixel: false,
            cell_pixels: None,
            xtversion: None,
            term_program: None,
            term: None,
            is_ssh: false,
            in_tmux: false,
            has_kitty_env: false,
            has_wt_env: false,
        }
    }
}

impl RasterCaps {
    /// Builds [`RasterCaps`] by combining startup-probed [`TerminalCaps`] with current process
    /// environment variables (`SSH_CONNECTION`, `SSH_TTY`, `TMUX`, `TERM_PROGRAM`, `TERM`,
    /// `KITTY_WINDOW_ID`, `WT_SESSION`).
    pub fn from_terminal_caps(caps: &TerminalCaps) -> Self {
        let is_ssh =
            std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some();
        let in_tmux = std::env::var_os("TMUX").is_some();
        let term_program = std::env::var("TERM_PROGRAM").ok();
        let term = std::env::var("TERM").ok();
        let has_kitty_env = std::env::var_os("KITTY_WINDOW_ID").is_some();
        let has_wt_env = std::env::var_os("WT_SESSION").is_some();

        Self {
            color_depth: caps.color_depth,
            kitty_graphics: caps.kitty_graphics,
            sixel: caps.supports_sixel(),
            cell_pixels: caps.cell_pixels,
            xtversion: caps.xtversion.clone(),
            term_program,
            term,
            is_ssh,
            in_tmux,
            has_kitty_env,
            has_wt_env,
        }
    }

    /// Resolves the best [`RasterProtocol`] for these capabilities following priority order:
    /// Kitty `U=1` > iTerm2 `OSC 1337` > Sixel (when enabled) > Unicode `HalfBlock`.
    pub fn resolve_protocol(&self, fallback: RasterFallback) -> RasterProtocol {
        let xtv = self.xtversion.as_deref().unwrap_or("");
        let tp = self.term_program.as_deref().unwrap_or("");
        let term = self.term.as_deref().unwrap_or("");

        // Konsole has inconsistent graphics placeholder support -> pure Unicode blocks.
        if contains_ascii_ci(xtv, "konsole") || contains_ascii_ci(tp, "konsole") {
            return RasterProtocol::Unicode(fallback);
        }

        // WezTerm & Contour lack Kitty U=1 Unicode placeholders -> blacklist Kitty.
        let is_wezterm = contains_ascii_ci(xtv, "wezterm") || contains_ascii_ci(tp, "wezterm");
        let is_contour = contains_ascii_ci(xtv, "contour") || contains_ascii_ci(tp, "contour");
        let kitty_blacklisted = is_wezterm || is_contour;

        let is_kitty_like = if self.in_tmux {
            // Inside tmux, inherited `KITTY_WINDOW_ID`/`TERM` do not guarantee `allow-passthrough`
            // is enabled; require an explicit Kitty `a=q` probe confirmation.
            self.kitty_graphics
        } else {
            self.kitty_graphics
                || self.has_kitty_env
                || contains_ascii_ci(xtv, "kitty")
                || contains_ascii_ci(xtv, "ghostty")
                || contains_ascii_ci(tp, "ghostty")
                || contains_ascii_ci(term, "xterm-kitty")
                || contains_ascii_ci(term, "xterm-ghostty")
        };

        if is_kitty_like && !kitty_blacklisted && self.color_depth == ColorDepth::TrueColor {
            return if self.is_ssh || !cfg!(unix) {
                RasterProtocol::KittyDirect
            } else {
                RasterProtocol::KittyShm
            };
        }

        // iTerm2 & WezTerm support OSC 1337 lossless PNG inline graphics.
        let is_iterm2 = is_wezterm
            || contains_ascii_ci(xtv, "iterm2")
            || contains_ascii_ci(tp, "iterm.app")
            || contains_ascii_ci(tp, "mintty");
        if is_iterm2 && self.color_depth == ColorDepth::TrueColor {
            return RasterProtocol::Iterm2;
        }

        // Sixel (Windows Terminal 1.22+, foot, xterm, mlterm, tmux >= 3.4) when compiled in.
        if sixel_supported_by_build() && self.sixel && !(self.has_wt_env && self.in_tmux) {
            return RasterProtocol::Sixel;
        }

        RasterProtocol::Unicode(fallback)
    }
}

/// Configuration for [`super::PixelPresenter`] caching, frame budget, and backpressure thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RasterConfig {
    /// Maximum cached raster entries before recency eviction.
    pub max_cache_entries: usize,
    /// Maximum total cached bytes before recency eviction.
    pub max_cache_bytes: usize,
    /// Soft byte budget per frame for new animated raster uploads before dropping extra updates.
    pub max_upload_bytes_per_frame: usize,
    /// Stdout write duration threshold above which backpressure engages.
    pub backpressure_threshold_ms: u64,
    /// Default pure-Unicode fallback mode.
    pub fallback: RasterFallback,
}

impl Default for RasterConfig {
    fn default() -> Self {
        Self {
            max_cache_entries: 64,
            max_cache_bytes: 32 * 1024 * 1024,
            max_upload_bytes_per_frame: 2 * 1024 * 1024,
            backpressure_threshold_ms: 40,
            fallback: RasterFallback::HalfBlock,
        }
    }
}

/// Cumulative runtime counters exposed by [`super::PixelPresenter::stats`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RasterStats {
    /// Number of newly encoded / uploaded rasters.
    pub uploads: u64,
    /// Number of steady-state cache hits avoiding re-encoding/re-upload.
    pub cache_hits: u64,
    /// Number of recency-evicted cache entries.
    pub evictions: u64,
    /// Number of animated raster updates dropped/coalesced under backpressure.
    pub dropped_frames: u64,
    /// Total escape bytes emitted across frames.
    pub bytes_emitted: u64,
}
