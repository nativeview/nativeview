//! Shared compact dropdown trigger-frame chrome helper ([`paint_dropdown_trigger_chrome`],
//! [`paint_trigger_label`]) reused across terminal picker leaves (`select`, `date-picker`,
//! `time-picker`).

use nativeview_abi::ColorRgba;

use crate::cell::CellAttrs;
use crate::paint::border::BorderGlyphs;
use crate::units::CellRect;

use super::TuiPainter;

/// Colors and border/background flags passed to [`paint_dropdown_trigger_chrome`].
#[derive(Debug, Clone, Copy)]
pub struct DropdownTriggerStyle {
    /// Opaque trigger background color.
    pub bg: ColorRgba,
    /// Idle trigger border color.
    pub border: ColorRgba,
    /// Accent color for focus, open, hover, and active states.
    pub accent: ColorRgba,
    /// Idle dropdown chevron color.
    pub chevron: ColorRgba,
    /// Disabled / muted color.
    pub muted: ColorRgba,
    /// Corner radius in logical points (`> 0.5` selects rounded borders when `height >= 3`).
    pub radius: f32,
    /// `true` when the node already defines an explicit background fill via `Visual`.
    pub has_explicit_bg: bool,
    /// `true` when the node already defines an explicit border via `Visual`.
    pub has_explicit_border: bool,
}

/// Interior label slot returned by [`paint_dropdown_trigger_chrome`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerTextSlot {
    /// Left column of the label area (node-local).
    pub x: u16,
    /// Row of the label area (node-local).
    pub y: u16,
    /// Available columns for the label (`> 0`).
    pub width: u16,
}

/// Paints a compact dropdown trigger frame (`[ label ▾ ]`, or mirrored `[ ▾ label ]` in RTL)
/// with `:focus`, `:hover`, `:active`, open, disabled, and narrow-width (`w = 1..=8`) support.
///
/// Returns `Some(TriggerTextSlot)` when at least one interior label column fits.
pub fn paint_dropdown_trigger_chrome(
    painter: &mut TuiPainter<'_>,
    rect: CellRect,
    is_open: bool,
    is_rtl: bool,
    disabled: bool,
    style: &DropdownTriggerStyle,
) -> Option<TriggerTextSlot> {
    if !style.has_explicit_bg && style.bg.a > 0 {
        painter.fill_rect(rect, style.bg);
    }
    let (w, h) = (rect.width, rect.height);
    if w == 0 || h == 0 {
        return None;
    }
    let row_y = rect.y.saturating_add(h.saturating_sub(1) / 2);
    let focused = painter.is_focused();
    let hovered = painter.is_hovered() && !disabled;
    let active = painter.is_active() && !disabled;
    let chev = if is_open { '▴' } else { '▾' };
    let frame_fg = if disabled {
        style.muted
    } else if focused || is_open || hovered || active {
        style.accent
    } else {
        style.border
    };

    if !style.has_explicit_border {
        if focused && !disabled {
            painter.stroke_focus_ring(rect, frame_fg);
        } else if h >= 3 && w >= 4 {
            let glyphs = if active {
                BorderGlyphs::HEAVY
            } else if style.radius > 0.5 {
                BorderGlyphs::ROUNDED
            } else {
                BorderGlyphs::SHARP
            };
            let b_attrs = if disabled {
                CellAttrs::DIM
            } else if hovered || active {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            painter.stroke_border(rect, glyphs, frame_fg, b_attrs);
        } else if w >= 3 {
            let b_attrs = if disabled {
                CellAttrs::DIM
            } else if active {
                CellAttrs::BOLD.union(CellAttrs::REVERSE)
            } else if is_open || hovered {
                CellAttrs::BOLD
            } else {
                CellAttrs::NONE
            };
            painter.put_char(rect.x, row_y, '[', frame_fg, None, b_attrs);
            painter.put_char(
                rect.x.saturating_add(w - 1),
                row_y,
                ']',
                frame_fg,
                None,
                b_attrs,
            );
        }
    } else if focused && !disabled {
        painter.stroke_focus_ring(rect, frame_fg);
    }

    let chev_fg = if disabled {
        style.muted
    } else if focused || is_open || hovered || active {
        style.accent
    } else {
        style.chevron
    };
    let chev_attrs = if disabled {
        CellAttrs::DIM
    } else if active {
        CellAttrs::BOLD.union(CellAttrs::REVERSE)
    } else if focused || is_open || hovered {
        CellAttrs::BOLD
    } else {
        CellAttrs::NONE
    };

    if w <= 3 {
        let cx = if w == 1 {
            rect.x
        } else {
            rect.x.saturating_add(w / 2)
        };
        painter.put_char(cx, row_y, chev, chev_fg, None, chev_attrs);
        return None;
    }

    // Gate outer padding on `w >= 9` and inner gap on `w >= 7` so narrow triggers (`w = 4..=8`,
    // especially `w = 6`) always preserve visible label columns.
    let pad = u16::from(w >= 9);
    let inner_l = rect.x.saturating_add(1 + pad);
    let inner_r = rect.x.saturating_add(w.saturating_sub(1 + pad));
    if inner_r <= inner_l {
        return None;
    }

    let chev_x = if is_rtl {
        inner_l
    } else {
        inner_r.saturating_sub(1)
    };
    painter.put_char(chev_x, row_y, chev, chev_fg, None, chev_attrs);

    let gap = u16::from(w >= 7);
    let (tx, tw) = if is_rtl {
        let start = inner_l.saturating_add(1 + gap);
        (start, inner_r.saturating_sub(start))
    } else {
        (inner_l, chev_x.saturating_sub(gap).saturating_sub(inner_l))
    };
    (tw > 0).then_some(TriggerTextSlot {
        x: tx,
        y: row_y,
        width: tw,
    })
}

/// Paints a single-line trigger label into `slot`, right-aligning when `is_rtl` and applying
/// `:focus`, `:hover`, `:active`, placeholder, and disabled attributes.
#[allow(clippy::too_many_arguments)]
pub fn paint_trigger_label(
    painter: &mut TuiPainter<'_>,
    slot: TriggerTextSlot,
    text: &str,
    is_placeholder: bool,
    is_rtl: bool,
    disabled: bool,
    fg: ColorRgba,
    muted: ColorRgba,
) {
    if slot.width == 0 || text.is_empty() {
        return;
    }
    let focused = painter.is_focused();
    let hovered = painter.is_hovered() && !disabled;
    let active = painter.is_active() && !disabled;
    let color = if disabled || is_placeholder {
        muted
    } else {
        fg
    };
    let mut attrs = if disabled {
        CellAttrs::DIM
    } else if is_placeholder {
        CellAttrs::ITALIC
    } else {
        CellAttrs::NONE
    };
    if active {
        attrs = attrs
            .union(CellAttrs::BOLD)
            .union(CellAttrs::REVERSE)
            .union(CellAttrs::UNDERLINE);
    } else if focused && !disabled {
        attrs = attrs.union(CellAttrs::BOLD).union(CellAttrs::REVERSE);
    } else if hovered {
        attrs = attrs.union(CellAttrs::UNDERLINE);
    }

    let draw_x = if is_rtl {
        let cols = painter.measure_text_cols(text).min(usize::from(slot.width)) as u16;
        slot.x.saturating_add(slot.width.saturating_sub(cols))
    } else {
        slot.x
    };
    let clip = CellRect::new(slot.x, slot.y, slot.width, 1);
    painter.with_clip(clip, |p| {
        p.draw_text(draw_x, slot.y, text, color, attrs);
    });
}
