//! Zero-allocation terminal cell calendar month grid painter for `nativeview-date-picker-tui`.

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{contrasting_ink, BorderGlyphs, CellAttrs, CellRect, TuiPainter};
use nativeview_date_picker::{days_in_month, normalize_date_bounds, pack_date, unpack_date, DATE_NONE};

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const WEEKDAY_HEADER_LTR: &str = "Mo Tu We Th Fr Sa Su";
const WEEKDAY_HEADER_RTL: &str = "Su Sa Fr Th We Tu Mo";

/// Resolved color palette passed to [`paint_calendar_month`].
#[derive(Debug, Clone, Copy)]
pub struct CalendarPalette {
    /// Calendar panel background color.
    pub bg: ColorRgba,
    /// Border stroke color.
    pub border: ColorRgba,
    /// Primary day and header text color.
    pub text: ColorRgba,
    /// Muted weekday header and out-of-range day text color.
    pub muted: ColorRgba,
    /// Accent fill/highlight color for the selected day and navigation glyphs.
    pub accent: ColorRgba,
}

/// Returns ISO weekday (`0 = Monday ..= 6 = Sunday`) for a valid Gregorian civil date.
#[inline]
pub const fn iso_weekday(year: i32, month: u8, day: u8) -> u8 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_since_unix = era * 146_097 + (doe as i64) - 719_468;
    // 1970-01-01 was Thursday (ISO weekday index 3 in 0=Mon..6=Sun).
    (days_since_unix + 3).rem_euclid(7) as u8
}

/// Formats `"Month YYYY"` (e.g. `"December 2026"`) into `buf` with zero heap allocations.
pub fn format_month_year(year: i32, month: u8, buf: &mut [u8; 20]) -> &str {
    let name = MONTH_NAMES
        .get(month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("Month");
    let nb = name.as_bytes();
    let mut len = nb.len().min(14);
    buf[..len].copy_from_slice(&nb[..len]);
    buf[len] = b' ';
    len += 1;
    let y = year.clamp(1, 9999) as u32;
    buf[len] = b'0' + ((y / 1000) % 10) as u8;
    buf[len + 1] = b'0' + ((y / 100) % 10) as u8;
    buf[len + 2] = b'0' + ((y / 10) % 10) as u8;
    buf[len + 3] = b'0' + (y % 10) as u8;
    len += 4;
    // SAFETY: All written bytes are ASCII letters, space, and digits.
    unsafe { core::str::from_utf8_unchecked(&buf[..len]) }
}

/// Paints a bordered Monday-first calendar month grid (`Mo Tu We Th Fr Sa Su`, mirrored in RTL)
/// into `rect` on `painter` with zero heap allocations.
///
/// Requires `rect.width >= 22` and `rect.height >= 10` (fitting all 6-week months without
/// clipping days 30–31). Highlights `selected` (when in the displayed month), underlines `today`
/// (optional packed `YYYYMMDD`), and dims days outside `[min, max]`.
#[allow(clippy::too_many_arguments)]
pub fn paint_calendar_month(
    painter: &mut TuiPainter<'_>,
    rect: CellRect,
    year: i32,
    month: u8,
    selected: i32,
    today: i32,
    min: i32,
    max: i32,
    is_rtl: bool,
    disabled: bool,
    focused: bool,
    palette: &CalendarPalette,
) {
    if rect.width < 22 || rect.height < 10 {
        return;
    }
    let dim = days_in_month(year, month);
    if dim == 0 {
        return;
    }

    let (lo, hi) = normalize_date_bounds(min, max);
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

    let inner_x = rect.x.saturating_add(1);
    let inner_w = rect.width.saturating_sub(2);
    let grid_x = inner_x.saturating_add(inner_w.saturating_sub(20) / 2);

    // Row 1: Month navigation header (`‹  December 2026  ›`, mirrored in RTL).
    let header_y = rect.y.saturating_add(1);
    let nav_fg = if disabled {
        palette.muted
    } else {
        palette.accent
    };
    let nav_attrs = if disabled {
        CellAttrs::DIM
    } else {
        CellAttrs::BOLD
    };
    let (left_nav, right_nav) = if is_rtl { ('›', '‹') } else { ('‹', '›') };
    painter.put_char(grid_x, header_y, left_nav, nav_fg, None, nav_attrs);
    painter.put_char(
        grid_x.saturating_add(19),
        header_y,
        right_nav,
        nav_fg,
        None,
        nav_attrs,
    );

    let mut title_buf = [0u8; 20];
    let title = format_month_year(year, month, &mut title_buf);
    let title_attrs = if disabled {
        CellAttrs::DIM
    } else {
        CellAttrs::BOLD
    };
    let title_rect = CellRect::new(grid_x.saturating_add(1), header_y, 18, 1);
    painter.draw_text_centered(title_rect, title, palette.text, title_attrs);

    // Row 2: Weekday headers (`Mo Tu We Th Fr Sa Su`, mirrored in RTL).
    let wd_y = rect.y.saturating_add(2);
    let wd_header = if is_rtl {
        WEEKDAY_HEADER_RTL
    } else {
        WEEKDAY_HEADER_LTR
    };
    painter.draw_text(
        grid_x,
        wd_y,
        wd_header,
        palette.muted,
        if disabled {
            CellAttrs::DIM
        } else {
            CellAttrs::NONE
        },
    );

    // Rows 3..: Day cells (all 6 weeks fit because `rect.height >= 10`).
    let first_col = usize::from(iso_weekday(year, month, 1));
    let avail_week_rows = usize::from(rect.height.saturating_sub(4)).min(6);
    let sel_day = unpack_date(selected).and_then(|(sy, sm, sd)| (sy == year && sm == month).then_some(sd));
    let today_day = unpack_date(today).and_then(|(ty, tm, td)| (ty == year && tm == month).then_some(td));

    for day in 1..=dim {
        let slot = first_col + usize::from(day - 1);
        let week = slot / 7;
        if week >= avail_week_rows {
            break;
        }
        let raw_col = slot % 7;
        let col = if is_rtl { 6 - raw_col } else { raw_col };
        let cx = grid_x.saturating_add((col * 3) as u16);
        let cy = rect.y.saturating_add(3 + week as u16);

        let packed = pack_date(year, month, day).unwrap_or(DATE_NONE);
        let out_of_range = (lo != DATE_NONE && packed < lo) || (hi != DATE_NONE && packed > hi);
        let is_selected = sel_day == Some(day);
        let is_today = today_day == Some(day);

        let mut day_buf = [b' '; 2];
        if day >= 10 {
            day_buf[0] = b'0' + (day / 10);
        }
        day_buf[1] = b'0' + (day % 10);
        // SAFETY: ASCII space and digits only.
        let day_str = unsafe { core::str::from_utf8_unchecked(&day_buf) };

        let (fg, bg, attrs) = if disabled || out_of_range {
            (palette.muted, None, CellAttrs::DIM)
        } else if is_selected {
            let mut a = CellAttrs::BOLD;
            if focused || active || is_today {
                a = a.union(CellAttrs::UNDERLINE);
            }
            (contrasting_ink(palette.accent), Some(palette.accent), a)
        } else if is_today {
            (
                palette.accent,
                None,
                CellAttrs::BOLD.union(CellAttrs::UNDERLINE),
            )
        } else {
            (palette.text, None, CellAttrs::NONE)
        };

        if let Some(fill) = bg {
            painter.fill_rect(CellRect::new(cx, cy, 2, 1), fill);
        }
        painter.draw_text(cx, cy, day_str, fg, attrs);
    }
}
