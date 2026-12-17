//! Versioned little-endian binary state codec (`NV_KITCHEN_SINK`) for 0ms web snapshots and
//! Tier-2 hot-swap restore.

use nativeview_desktop_menu::DesktopMenuCapabilities;
use nativeview_i18n::CalendarDate;
use nativeview_ui::{Appearance, DateRange, PlatformLook, ThemeMode};

use super::{
    AccentPreset, ChromeMode, DensityPreset, GallerySection, KitchenSinkState, LocalePreset,
    SpringPreset,
};

/// 16-byte self-documenting ASCII magic identifying a binary Kitchen Sink state payload.
pub const KITCHEN_SINK_STATE_MAGIC: [u8; 16] = *b"NV_KITCHEN_SINK\0";

/// Schema version embedded in binary Kitchen Sink state snapshots.
pub const KITCHEN_SINK_STATE_VERSION: u32 = 3;

const MAX_STR_LEN: usize = 2048;
const MAX_MULTI_ITEMS: usize = 16;

fn push_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = bytes.len().min(MAX_STR_LEN);
    let valid_len = if len < bytes.len() {
        s.floor_char_boundary(len)
    } else {
        len
    };
    out.extend_from_slice(&(valid_len as u16).to_le_bytes());
    out.extend_from_slice(&bytes[..valid_len]);
}

fn push_date(out: &mut Vec<u8>, date: CalendarDate) {
    out.extend_from_slice(&date.year.to_le_bytes());
    out.push(date.month);
    out.push(date.day);
}

fn read_u8(bytes: &[u8], pos: &mut usize) -> Option<u8> {
    let v = *bytes.get(*pos)?;
    *pos += 1;
    Some(v)
}

fn read_u16(bytes: &[u8], pos: &mut usize) -> Option<u16> {
    let slice = bytes.get(*pos..*pos + 2)?;
    *pos += 2;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_i32(bytes: &[u8], pos: &mut usize) -> Option<i32> {
    let slice = bytes.get(*pos..*pos + 4)?;
    *pos += 4;
    Some(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_date(bytes: &[u8], pos: &mut usize) -> Option<CalendarDate> {
    let year = read_i32(bytes, pos)?;
    let month = read_u8(bytes, pos)?;
    let day = read_u8(bytes, pos)?;
    CalendarDate::new(year, month, day).ok()
}

fn read_str(bytes: &[u8], pos: &mut usize) -> Option<String> {
    let len = read_u16(bytes, pos)? as usize;
    if len > MAX_STR_LEN {
        return None;
    }
    let slice = bytes.get(*pos..*pos + len)?;
    *pos += len;
    std::str::from_utf8(slice).ok().map(str::to_owned)
}

fn decode_platform_look(raw: u8) -> Option<PlatformLook> {
    PlatformLook::ALL.into_iter().find(|&look| look as u8 == raw)
}

/// Encodes `KitchenSinkState` into a compact little-endian binary payload.
pub fn encode_kitchen_sink_state(state: &KitchenSinkState) -> Vec<u8> {
    let mut out = Vec::with_capacity(180);
    out.extend_from_slice(&KITCHEN_SINK_STATE_MAGIC);
    out.extend_from_slice(&(KITCHEN_SINK_STATE_VERSION as u16).to_le_bytes());
    out.push(state.active_section as u8);
    out.push(state.theme_mode.as_u8());
    out.push(state.density as u8);
    out.push(state.locale as u8);

    let mut flags = 0u8;
    if state.pseudo_locale {
        flags |= 1 << 0;
    }
    if state.reduced_motion {
        flags |= 1 << 1;
    }
    if state.checkbox_terms {
        flags |= 1 << 2;
    }
    if state.checkbox_indeterminate {
        flags |= 1 << 3;
    }
    if state.switch_notifications {
        flags |= 1 << 4;
    }
    if state.switch_telemetry {
        flags |= 1 << 5;
    }
    if state.motion_toggled {
        flags |= 1 << 6;
    }
    out.push(flags);
    out.push(state.spring_preset as u8);
    out.extend_from_slice(&state.counter.to_le_bytes());

    match state.selected_date {
        Some(d) => {
            out.push(1);
            push_date(&mut out, d);
        }
        None => out.push(0),
    }

    match state.selected_range {
        Some(r) => {
            let norm = r.normalized();
            out.push(1);
            push_date(&mut out, norm.start);
            push_date(&mut out, norm.end);
        }
        None => out.push(0),
    }

    push_str(&mut out, &state.combobox_single);
    let multi_count = state.combobox_multi.len().min(MAX_MULTI_ITEMS);
    out.push(multi_count as u8);
    for item in state.combobox_multi.iter().take(multi_count) {
        push_str(&mut out, item);
    }
    push_str(&mut out, &state.notes);
    push_str(&mut out, &state.active_tab);
    out.push(state.platform_look as u8);
    out.push(state.accent as u8);
    out
}

/// Decodes a versioned binary payload back into `KitchenSinkState`, rejecting
/// corrupt, truncated, version-mismatched, or trailing-byte inputs cleanly.
pub fn decode_kitchen_sink_state(bytes: &[u8]) -> Option<KitchenSinkState> {
    if bytes.len() < KITCHEN_SINK_STATE_MAGIC.len() + 12
        || bytes[0..KITCHEN_SINK_STATE_MAGIC.len()] != KITCHEN_SINK_STATE_MAGIC
    {
        return None;
    }
    let mut pos = KITCHEN_SINK_STATE_MAGIC.len();
    let ver = read_u16(bytes, &mut pos)? as u32;
    if ver != KITCHEN_SINK_STATE_VERSION {
        return None;
    }
    let active_section = GallerySection::try_from_u8(read_u8(bytes, &mut pos)?)?;
    let theme_mode = ThemeMode::try_from_u8(read_u8(bytes, &mut pos)?)?;
    let density = DensityPreset::try_from_u8(read_u8(bytes, &mut pos)?)?;
    let locale = LocalePreset::try_from_u8(read_u8(bytes, &mut pos)?)?;
    let flags = read_u8(bytes, &mut pos)?;
    if flags & (1 << 7) != 0 {
        return None;
    }
    let spring_preset = SpringPreset::try_from_u8(read_u8(bytes, &mut pos)?)?;
    let counter = read_i32(bytes, &mut pos)?;

    let selected_date = match read_u8(bytes, &mut pos)? {
        0 => None,
        1 => Some(read_date(bytes, &mut pos)?),
        _ => return None,
    };

    let selected_range = match read_u8(bytes, &mut pos)? {
        0 => None,
        1 => {
            let start = read_date(bytes, &mut pos)?;
            let end = read_date(bytes, &mut pos)?;
            Some(DateRange::new(start, end))
        }
        _ => return None,
    };

    let combobox_single = read_str(bytes, &mut pos)?;
    let multi_count = read_u8(bytes, &mut pos)? as usize;
    if multi_count > MAX_MULTI_ITEMS {
        return None;
    }
    let mut combobox_multi = Vec::with_capacity(multi_count);
    for _ in 0..multi_count {
        combobox_multi.push(read_str(bytes, &mut pos)?);
    }
    let notes = read_str(bytes, &mut pos)?;
    let active_tab = read_str(bytes, &mut pos)?;
    let platform_look = decode_platform_look(read_u8(bytes, &mut pos)?)?;
    let accent = AccentPreset::try_from_u8(read_u8(bytes, &mut pos)?)?;

    if pos != bytes.len() {
        return None;
    }

    Some(KitchenSinkState {
        active_section,
        theme_mode,
        os: Appearance::DARK,
        chrome_mode: ChromeMode::Full,
        presentation: nativeview_ui::PresentationPresetKey::Adaptive,
        platform_look,
        accent,
        text_scale_override: None,
        density,
        locale,
        pseudo_locale: (flags & (1 << 0)) != 0,
        reduced_motion: (flags & (1 << 1)) != 0,
        counter,
        checkbox_terms: (flags & (1 << 2)) != 0,
        checkbox_indeterminate: (flags & (1 << 3)) != 0,
        switch_notifications: (flags & (1 << 4)) != 0,
        switch_telemetry: (flags & (1 << 5)) != 0,
        combobox_single,
        combobox_multi,
        selected_date,
        selected_range,
        notes,
        spring_preset,
        motion_toggled: (flags & (1 << 6)) != 0,
        active_tab,
        desktop_menu_caps: DesktopMenuCapabilities::default(),
        desktop_menu_installed: false,
        desktop_tray_active: false,
        desktop_menu_last_event: "None".to_owned(),
    })
}
