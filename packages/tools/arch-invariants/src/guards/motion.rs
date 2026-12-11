//! Motion module guards:
//!
//! - `[INV:motion-web-zero-raf]`: `nativeview-motion-web` plays everything as CSS / Web
//!   Animations with event-driven completion, so its production sources never request an
//!   animation frame (`request_animation_frame` / `requestAnimationFrame`).
//! - `[INV:motion-single-engine]`: `nativeview-motion`'s compositor driver
//!   (`packages/modules/motion/src/compositor`) evaluates springs, decays and timed transitions
//!   only through `nativeview-motion`'s shared engine, so its production sources never construct a
//!   `SpringState`, `DecayState` or `TimedTransition` themselves.
//!
//! Tokens match as whole identifiers (so a struct literal, alias, or `<SpringState>::new` is
//! caught while `MySpringState` or `request_animation_frame_count` is not). Comments are ignored;
//! string literals are scanned (a `Reflect` lookup of `"requestAnimationFrame"` is still a frame
//! request). Every production source is scanned (Rust and any bundled JS / TS); `#[cfg(test)]`
//! code is exempt.

use crate::source::lexer::{Strip, strip_path};
use crate::source_files::{line_in_ranges, rust_cfg_test_ranges};
use crate::{RepoIndex, Violation};

/// Production sources of `nativeview-motion-web`.
pub const MOTION_WEB_SRC: &str = "packages/modules/motion/web/src";
/// Production sources of `nativeview-motion`'s shared compositor driver (Skia + TUI).
pub const MOTION_COMPOSITOR_SRC: &str = "packages/modules/motion/src/compositor";
/// Frame-request spellings banned from [`MOTION_WEB_SRC`].
pub const RAF_TOKENS: &[&str] = &["request_animation_frame", "requestAnimationFrame"];
/// Solver types banned from [`MOTION_COMPOSITOR_SRC`] (any use: construction, literal, or alias).
pub const SOLVER_TOKENS: &[&str] = &["SpringState", "DecayState", "TimedTransition"];

/// Enforces `[INV:motion-web-zero-raf]`.
pub fn check_motion_web_zero_raf(idx: &RepoIndex) -> Vec<Violation> {
    scan_dir(
        idx,
        MOTION_WEB_SRC,
        RAF_TOKENS,
        "`nativeview-motion-web` requests an animation frame ([INV:motion-web-zero-raf]); play it as CSS / WAAPI with event-driven completion",
    )
}

/// Enforces `[INV:motion-single-engine]`.
pub fn check_motion_single_engine(idx: &RepoIndex) -> Vec<Violation> {
    scan_dir(
        idx,
        MOTION_COMPOSITOR_SRC,
        SOLVER_TOKENS,
        "`nativeview-motion::compositor` constructs its own physics solver ([INV:motion-single-engine]); evaluate through `nativeview-motion`'s engine",
    )
}

fn scan_dir(idx: &RepoIndex, dir: &str, tokens: &[&str], reason: &str) -> Vec<Violation> {
    let mut out = Vec::new();
    for rel in idx.files_under(dir) {
        if !idx.is_production_source(&rel) {
            continue;
        }
        if let Some(raw) = idx.read_text(&rel) {
            out.extend(scan_source(&rel, &raw, tokens, reason));
        }
    }
    out
}

/// Every line of `raw` (comments stripped, `#[cfg(test)]` code skipped) that uses one of
/// `tokens` as a whole identifier path.
pub fn scan_source(rel: &str, raw: &str, tokens: &[&str], reason: &str) -> Vec<Violation> {
    let code = strip_path(rel, raw, Strip::Comments).unwrap_or_else(|| raw.to_owned());
    let tests = rust_cfg_test_ranges(rel, raw);
    let mut out = Vec::new();
    for (i, line) in code.lines().enumerate() {
        if line_in_ranges(i + 1, &tests) {
            continue;
        }
        if let Some(token) = tokens.iter().find(|t| contains_token(line, t)) {
            out.push(Violation::new(rel, i + 1, raw.lines().nth(i).unwrap_or(line).trim(), format!("{reason} (`{token}`)")));
        }
    }
    out
}

/// `token` in `line` as a whole identifier: neither preceded nor followed by an identifier
/// character.
fn contains_token(line: &str, token: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    line.match_indices(token).any(|(at, _)| {
        !line[..at].chars().next_back().is_some_and(ident) && !line[at + token.len()..].chars().next().is_some_and(ident)
    })
}
