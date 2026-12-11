//! Zero-allocation wall-clock segment parsing, stepping, and highlighting helpers for
//! `nativeview-time-picker-tui`.

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{contrasting_ink, BorderGlyphs, CellAttrs, CellRect, TuiPainter};
use nativeview_time_picker::{
    clamp_time, normalize_step_seconds, normalize_time_bounds, pack_time, step_time_seconds,
    unpack_time, MAX_TIME_SECONDS, TIME_NONE,
};

/// Active editable field inside a terminal time picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TimeSegment {
    /// Hour field (`00..=23` in 24h or `1..=12` in 12h).
    #[default]
    Hour,
    /// Minute field (`00..=59`).
    Minute,
    /// Second field (`00..=59`, visible when `shows_seconds(step_seconds)` is `true`).
    Second,
    /// Meridiem indicator (`AM` / `PM`, visible when `!use_24h`).
    Period,
}

impl TimeSegment {
    /// Moves focus to the next visible segment for `(use_24h, with_seconds)`.
    #[inline]
    pub const fn next(self, use_24h: bool, with_seconds: bool) -> Self {
        match self {
            Self::Hour => Self::Minute,
            Self::Minute => {
                if with_seconds {
                    Self::Second
                } else if !use_24h {
                    Self::Period
                } else {
                    Self::Hour
                }
            }
            Self::Second => {
                if !use_24h {
                    Self::Period
                } else {
                    Self::Hour
                }
            }
            Self::Period => Self::Hour,
        }
    }

    /// Moves focus to the previous visible segment for `(use_24h, with_seconds)`.
    #[inline]
    pub const fn prev(self, use_24h: bool, with_seconds: bool) -> Self {
        match self {
            Self::Hour => {
                if !use_24h {
                    Self::Period
                } else if with_seconds {
                    Self::Second
                } else {
                    Self::Minute
                }
            }
            Self::Minute => Self::Hour,
            Self::Second => Self::Minute,
            Self::Period => {
                if with_seconds {
                    Self::Second
                } else {
                    Self::Minute
                }
            }
        }
    }
}

/// Steps `secs` along `segment` by `delta` (`+1` / `-1`), clamping to normalized `[min, max]`.
///
/// Returns `Some(next_secs)` when the value changed, or `None` when already pinned at a bound.
#[inline]
pub const fn step_time_segment(
    secs: i32,
    min: i32,
    max: i32,
    step_seconds: u32,
    segment: TimeSegment,
    delta: i32,
) -> Option<i32> {
    if delta == 0 {
        return None;
    }
    let (lo, hi) = normalize_time_bounds(min, max);
    let step = normalize_step_seconds(step_seconds);
    if unpack_time(secs).is_none() {
        let seed = if lo != TIME_NONE { lo } else { 0 };
        return Some(clamp_time(seed, lo, hi));
    }
    match segment {
        TimeSegment::Hour => {
            let candidate = secs.saturating_add(delta.saturating_mul(3600));
            let bounded = if candidate < 0 {
                0
            } else if candidate > MAX_TIME_SECONDS {
                MAX_TIME_SECONDS
            } else {
                candidate
            };
            let clamped = clamp_time(bounded, lo, hi);
            if clamped != secs {
                Some(clamped)
            } else {
                None
            }
        }
        TimeSegment::Minute => {
            let min_step = if step >= 60 { step } else { 60 };
            step_time_seconds(secs, lo, hi, min_step, delta)
        }
        TimeSegment::Second => step_time_seconds(secs, lo, hi, step, delta),
        TimeSegment::Period => {
            let Some((h, m, s)) = unpack_time(secs) else {
                return None;
            };
            let toggled_h = if h < 12 { h + 12 } else { h - 12 };
            let Some(toggled) = pack_time(toggled_h, m, s) else {
                return None;
            };
            let clamped = clamp_time(toggled, lo, hi);
            if clamped != secs {
                Some(clamped)
            } else {
                None
            }
        }
    }
}

/// Resolved color palette for [`paint_time_segments`] and [`paint_time_stepper_popup`].
#[derive(Debug, Clone, Copy)]
pub struct TimePalette {
    /// Control background color.
    pub bg: ColorRgba,
    /// Control border color.
    pub border: ColorRgba,
    /// Primary time text color.
    pub text: ColorRgba,
    /// Muted separator and placeholder color.
    pub muted: ColorRgba,
    /// Icon color.
    pub icon: ColorRgba,
    /// Accent color for focused borders and active segment fill.
    pub accent: ColorRgba,
}

/// Token produced by [`for_each_time_token`] when scanning formatted wall-clock text.
enum TimeToken<'a> {
    Separator(char),
    Segment {
        kind: TimeSegment,
        text: &'a str,
    },
}

/// Scans formatted wall-clock text (`"14:30"`, `"2:30 PM"`, `"14:30:45"`) into separator chars and
/// typed [`TimeSegment`] slices with zero heap allocations.
fn for_each_time_token<'a>(formatted: &'a str, mut f: impl FnMut(TimeToken<'a>)) {
    let bytes = formatted.as_bytes();
    let mut i = 0usize;
    let mut colon_idx = 0u8;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b':' || b == b' ' {
            if b == b':' {
                colon_idx = colon_idx.saturating_add(1);
            }
            f(TimeToken::Separator(b as char));
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i] != b':' && bytes[i] != b' ' {
            i += 1;
        }
        let text = &formatted[start..i];
        let kind = if bytes[start].is_ascii_alphabetic() {
            TimeSegment::Period
        } else {
            match colon_idx {
                0 => TimeSegment::Hour,
                1 => TimeSegment::Minute,
                _ => TimeSegment::Second,
            }
        };
        f(TimeToken::Segment { kind, text });
    }
}

/// Paints formatted wall-clock text (`"14:30"`, `"2:30 PM"`, `"14:30:45"`, etc.) at `(x, y)`
/// clipped to `max_w` columns with per-segment highlighting when `focused && !disabled`.
#[allow(clippy::too_many_arguments)]
pub fn paint_time_segments(
    painter: &mut TuiPainter<'_>,
    x: u16,
    y: u16,
    max_w: u16,
    formatted: &str,
    active_segment: TimeSegment,
    focused: bool,
    disabled: bool,
    palette: &TimePalette,
) {
    if max_w == 0 || formatted.is_empty() {
        return;
    }
    let clip = CellRect::new(x, y, max_w, 1);
    if !focused || disabled {
        let hovered = painter.is_hovered() && !disabled;
        let active = painter.is_active() && !disabled;
        let attrs = if disabled {
            CellAttrs::DIM
        } else if active {
            CellAttrs::BOLD
                .union(CellAttrs::REVERSE)
                .union(CellAttrs::UNDERLINE)
        } else if hovered {
            CellAttrs::UNDERLINE
        } else {
            CellAttrs::NONE
        };
        painter.with_clip(clip, |p| {
            p.draw_text(x, y, formatted, palette.text, attrs);
        });
        return;
    }

    let limit_x = x.saturating_add(max_w);
    let mut cur_x = x;
    for_each_time_token(formatted, |tok| {
        if cur_x >= limit_x {
            return;
        }
        match tok {
            TimeToken::Separator(ch) => {
                painter.with_clip(clip, |p| {
                    p.put_char(cur_x, y, ch, palette.muted, None, CellAttrs::NONE);
                });
                cur_x = cur_x.saturating_add(1);
            }
            TimeToken::Segment { kind, text } => {
                let seg_cols = painter
                    .measure_text_cols(text)
                    .min(usize::from(u16::MAX)) as u16;
                let vis_w = seg_cols.min(limit_x.saturating_sub(cur_x));
                let seg_rect = CellRect::new(cur_x, y, vis_w, 1);
                let is_active = kind == active_segment;
                painter.with_clip(clip, |p| {
                    if is_active {
                        p.fill_rect(seg_rect, palette.accent);
                        p.draw_text(
                            cur_x,
                            y,
                            text,
                            contrasting_ink(palette.accent),
                            CellAttrs::BOLD.union(CellAttrs::UNDERLINE),
                        );
                    } else {
                        p.draw_text(
                            cur_x,
                            y,
                            text,
                            palette.text,
                            CellAttrs::BOLD.union(CellAttrs::UNDERLINE),
                        );
                    }
                });
                cur_x = cur_x.saturating_add(seg_cols);
            }
        }
    });
}

/// Paints a compact 5-row bordered segment stepper popup (`▲` / `HH : MM [AM]` / `▼`) into `rect`
/// with zero heap allocations.
#[allow(clippy::too_many_arguments)]
pub fn paint_time_stepper_popup(
    painter: &mut TuiPainter<'_>,
    rect: CellRect,
    formatted: &str,
    active_segment: TimeSegment,
    is_rtl: bool,
    focused: bool,
    disabled: bool,
    palette: &TimePalette,
) {
    if rect.width < 12 || rect.height < 5 {
        return;
    }
    if palette.bg.a > 0 {
        painter.fill_rect(rect, palette.bg);
    }
    let hovered = painter.is_hovered() && !disabled;
    let active = painter.is_active() && !disabled;
    if (focused || active) && !disabled {
        painter.stroke_focus_ring(rect, palette.accent);
    } else if hovered {
        painter.stroke_border(rect, BorderGlyphs::ROUNDED, palette.accent, CellAttrs::BOLD);
    } else {
        painter.stroke_border(rect, BorderGlyphs::ROUNDED, palette.border, CellAttrs::NONE);
    }

    let inner_w = rect.width.saturating_sub(2);
    let text_cols = painter
        .measure_text_cols(formatted)
        .min(usize::from(inner_w)) as u16;
    let start_x = if is_rtl {
        rect.x
            .saturating_add(1)
            .saturating_add(inner_w.saturating_sub(text_cols).saturating_sub(1))
    } else {
        rect.x
            .saturating_add(1)
            .saturating_add(inner_w.saturating_sub(text_cols) / 2)
    };
    let up_y = rect.y.saturating_add(1);
    let val_y = rect.y.saturating_add(2);
    let dn_y = rect.y.saturating_add(3);

    // Draw ▲/▼ hints above and below each segment center.
    let mut col_off = 0u16;
    for_each_time_token(formatted, |tok| match tok {
        TimeToken::Separator(_) => {
            col_off = col_off.saturating_add(1);
        }
        TimeToken::Segment { kind, text } => {
            let seg_cols = painter
                .measure_text_cols(text)
                .min(usize::from(u16::MAX)) as u16;
            let mid_off = col_off.saturating_add(seg_cols / 2);
            if mid_off < inner_w {
                let ax = start_x.saturating_add(mid_off);
                let is_active = kind == active_segment && !disabled;
                let arrow_fg = if disabled {
                    palette.muted
                } else if is_active {
                    palette.accent
                } else {
                    palette.muted
                };
                let arrow_attrs = if disabled {
                    CellAttrs::DIM
                } else if is_active {
                    CellAttrs::BOLD
                } else {
                    CellAttrs::NONE
                };
                painter.put_char(ax, up_y, '▲', arrow_fg, None, arrow_attrs);
                painter.put_char(ax, dn_y, '▼', arrow_fg, None, arrow_attrs);
            }
            col_off = col_off.saturating_add(seg_cols);
        }
    });

    paint_time_segments(
        painter,
        start_x,
        val_y,
        text_cols,
        formatted,
        active_segment,
        focused,
        disabled,
        palette,
    );
}
