//! Extended browser `Intl.*` bindings for `wasm32`: IANA timezones, zoned date-time
//! formatting, `DateTimeFormat.formatRange`, compact numbers/currencies,
//! `Intl.DurationFormat`, and `Intl.Collator`.

use std::cmp::Ordering;

use wasm_bindgen::prelude::*;

use crate::collate::CollationOptions;
use crate::format::{CalendarDate, CompactDisplay, DateStyle, DurationParts, DurationStyle, TimeStyle};
use crate::locale::LocaleId;
use crate::tz::ZonedDateTime;

#[wasm_bindgen(inline_js = r#"
const _extCache = new Map();
function _extCached(key, create) {
  let v = _extCache.get(key);
  if (v !== undefined) return v;
  v = create();
  if (_extCache.size >= 64) {
    const first = _extCache.keys().next().value;
    _extCache.delete(first);
  }
  _extCache.set(key, v);
  return v;
}

export function nv_intl_system_time_zone() {
  try {
    if (typeof Intl === "undefined" || typeof Intl.DateTimeFormat !== "function") return undefined;
    const tz = new Intl.DateTimeFormat().resolvedOptions().timeZone;
    return typeof tz === "string" && tz.length > 0 ? tz : undefined;
  } catch {
    return undefined;
  }
}

export function nv_intl_list_time_zones() {
  try {
    if (typeof Intl === "undefined" || typeof Intl.supportedValuesOf !== "function") return undefined;
    const list = Intl.supportedValuesOf("timeZone");
    return Array.isArray(list) && list.length > 0 ? list.join("\n") : undefined;
  } catch {
    return undefined;
  }
}

function _nvIntlOffsetParts(tzId, epochS, withShort) {
  if (typeof Intl === "undefined" || typeof Intl.DateTimeFormat !== "function") return null;
  const ms = Number(epochS) * 1000;
  if (!Number.isFinite(ms) || Math.abs(ms) > 8.64e15) return null;
  const dtf = _extCached((withShort ? "tzo|" : "tzs|") + tzId, () => new Intl.DateTimeFormat("en-US", {
    timeZone: tzId, era: "short", year: "numeric", month: "2-digit", day: "2-digit",
    hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23",
    ...(withShort ? { timeZoneName: "short" } : {}),
  }));
  const parts = dtf.formatToParts(new Date(ms));
  let y = 1970, mo = 1, d = 1, h = 0, mi = 0, s = 0, abbr = tzId, isBce = false;
  for (let i = 0; i < parts.length; i++) {
    const p = parts[i];
    if (p.type === "era" && p.value && p.value.indexOf("B") >= 0) isBce = true;
    else if (p.type === "year") y = parseInt(p.value, 10);
    else if (p.type === "month") mo = parseInt(p.value, 10);
    else if (p.type === "day") d = parseInt(p.value, 10);
    else if (p.type === "hour") h = parseInt(p.value, 10) % 24;
    else if (p.type === "minute") mi = parseInt(p.value, 10);
    else if (p.type === "second") s = parseInt(p.value, 10);
    else if (p.type === "timeZoneName" && p.value) abbr = p.value;
  }
  if (isBce) y = 1 - y;
  const asUtc = new Date(0);
  asUtc.setUTCFullYear(y, mo - 1, d);
  asUtc.setUTCHours(h, mi, s, 0);
  const offSec = Math.round((asUtc.getTime() - ms) / 1000);
  if (!Number.isFinite(offSec) || Math.abs(offSec) > 18 * 3600) return null;
  return { offSec, abbr, ms };
}

export function nv_intl_time_zone_offset_secs(tzId, epochS) {
  try {
    const r = _nvIntlOffsetParts(tzId, epochS, false);
    return r ? r.offSec : Number.NaN;
  } catch {
    return Number.NaN;
  }
}

export function nv_intl_time_zone_offset(tzId, epochS) {
  try {
    const r = _nvIntlOffsetParts(tzId, epochS, true);
    if (!r) return undefined;
    let longName = "";
    try {
      const ldtf = _extCached("tzl|" + tzId, () => new Intl.DateTimeFormat("en-US", {
        timeZone: tzId,
        timeZoneName: "long",
      }));
      const lp = ldtf.formatToParts(new Date(r.ms));
      for (let i = 0; i < lp.length; i++) {
        if (lp[i].type === "timeZoneName" && lp[i].value) {
          longName = lp[i].value;
          break;
        }
      }
    } catch {}
    return r.offSec + "\x1f" + r.abbr + "\x1f" + longName;
  } catch {
    return undefined;
  }
}

export function nv_intl_format_zoned(locale, epochS, tzId, dateStyleCode, timeStyleCode, showTz) {
  try {
    if (typeof Intl === "undefined" || typeof Intl.DateTimeFormat !== "function") return undefined;
    const dName = dateStyleCode === 0 ? "short" : dateStyleCode === 1 ? "medium" : dateStyleCode === 2 ? "long" : "";
    const tName = timeStyleCode === 0 ? "short" : timeStyleCode === 1 ? "medium" : "";
    const key = "z|" + locale + "|" + tzId + "|" + dName + "|" + tName + "|" + (showTz ? 1 : 0);
    const dtf = _extCached(key, () => {
      const opts = { timeZone: tzId };
      if (dName) opts.dateStyle = dName;
      if (tName) opts.timeStyle = tName;
      if (showTz && !dName && !tName) opts.timeZoneName = "short";
      return new Intl.DateTimeFormat(locale, opts);
    });
    return dtf.format(new Date(Number(epochS) * 1000));
  } catch {
    return undefined;
  }
}

export function nv_intl_format_date_range(locale, sy, sm, sd, ey, em, ed, styleCode) {
  try {
    if (typeof Intl === "undefined" || typeof Intl.DateTimeFormat !== "function") return undefined;
    const style = styleCode === 0 ? "short" : styleCode === 1 ? "medium" : "long";
    const dtf = _extCached("dr|" + locale + "|" + style, () =>
      new Intl.DateTimeFormat(locale, { dateStyle: style, timeZone: "UTC" })
    );
    if (typeof dtf.formatRange !== "function") return undefined;
    const a = new Date(0);
    a.setUTCFullYear(sy, sm - 1, sd);
    const b = new Date(0);
    b.setUTCFullYear(ey, em - 1, ed);
    return dtf.formatRange(a, b);
  } catch {
    return undefined;
  }
}

export function nv_intl_format_compact_number(locale, value, display) {
  try {
    if (typeof Intl === "undefined" || typeof Intl.NumberFormat !== "function") return undefined;
    const nf = _extCached("cn|" + locale + "|" + display, () =>
      new Intl.NumberFormat(locale, { notation: "compact", compactDisplay: display })
    );
    return nf.format(Object.is(value, -0) ? 0 : value);
  } catch {
    return undefined;
  }
}

export function nv_intl_format_compact_currency(locale, amount, currency, display) {
  try {
    if (typeof Intl === "undefined" || typeof Intl.NumberFormat !== "function") return undefined;
    const nf = _extCached("cc|" + locale + "|" + currency + "|" + display, () =>
      new Intl.NumberFormat(locale, {
        style: "currency",
        currency,
        notation: "compact",
        compactDisplay: display,
      })
    );
    return nf.format(Object.is(amount, -0) ? 0 : amount);
  } catch {
    return undefined;
  }
}

export function nv_intl_format_duration(locale, style, y, mo, w, d, h, mi, s, ms) {
  try {
    if (typeof Intl === "undefined" || typeof Intl.DurationFormat !== "function") return undefined;
    const df = _extCached("dur|" + locale + "|" + style, () =>
      new Intl.DurationFormat(locale, { style })
    );
    const dur = {};
    if (y) dur.years = Number(y);
    if (mo) dur.months = Number(mo);
    if (w) dur.weeks = Number(w);
    if (d) dur.days = Number(d);
    if (h) dur.hours = Number(h);
    if (mi) dur.minutes = Number(mi);
    if (s) dur.seconds = Number(s);
    if (ms) dur.milliseconds = Number(ms);
    if (Object.keys(dur).length === 0) dur.seconds = 0;
    return df.format(dur);
  } catch {
    return undefined;
  }
}

export function nv_intl_compare(locale, a, b, sensitivity, numeric, ignorePunct, caseFirst) {
  try {
    if (typeof Intl === "undefined" || typeof Intl.Collator !== "function") return 127;
    const key = "col|" + locale + "|" + sensitivity + "|" + (numeric ? 1 : 0) + "|" + (ignorePunct ? 1 : 0) + "|" + caseFirst;
    const col = _extCached(key, () => new Intl.Collator(locale, {
      sensitivity,
      numeric: !!numeric,
      ignorePunctuation: !!ignorePunct,
      caseFirst,
    }));
    const r = col.compare(a, b);
    return r < 0 ? -1 : r > 0 ? 1 : 0;
  } catch {
    return 127;
  }
}
"#)]
extern "C" {
    fn nv_intl_system_time_zone() -> Option<String>;
    fn nv_intl_list_time_zones() -> Option<String>;
    fn nv_intl_time_zone_offset_secs(tz_id: &str, epoch_s: f64) -> f64;
    fn nv_intl_time_zone_offset(tz_id: &str, epoch_s: f64) -> Option<String>;
    fn nv_intl_format_zoned(
        locale: &str,
        epoch_s: f64,
        tz_id: &str,
        date_style_code: i8,
        time_style_code: i8,
        show_tz: bool,
    ) -> Option<String>;
    fn nv_intl_format_date_range(
        locale: &str,
        sy: i32,
        sm: u8,
        sd: u8,
        ey: i32,
        em: u8,
        ed: u8,
        style_code: u8,
    ) -> Option<String>;
    fn nv_intl_format_compact_number(locale: &str, value: f64, display: &str) -> Option<String>;
    fn nv_intl_format_compact_currency(
        locale: &str,
        amount: f64,
        currency: &str,
        display: &str,
    ) -> Option<String>;
    fn nv_intl_format_duration(
        locale: &str,
        style: &str,
        y: f64,
        mo: f64,
        w: f64,
        d: f64,
        h: f64,
        mi: f64,
        s: f64,
        ms: f64,
    ) -> Option<String>;
    fn nv_intl_compare(
        locale: &str,
        a: &str,
        b: &str,
        sensitivity: &str,
        numeric: bool,
        ignore_punct: bool,
        case_first: &str,
    ) -> i8;
}

pub fn system_time_zone() -> Option<String> {
    nv_intl_system_time_zone()
}

pub fn list_time_zones() -> Option<Vec<String>> {
    let raw = nv_intl_list_time_zones()?;
    let list: Vec<String> = raw
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    (!list.is_empty()).then_some(list)
}

/// Zero-string-allocation numeric UTC offset lookup in seconds via browser `Intl.DateTimeFormat`.
pub fn time_zone_offset_seconds_at(id: &str, epoch_s: i64) -> Option<i32> {
    let raw = nv_intl_time_zone_offset_secs(id, epoch_s as f64);
    if !raw.is_finite() {
        return None;
    }
    let secs = raw as i32;
    (secs.abs() <= 18 * 3_600).then_some(secs)
}

pub fn time_zone_offset_at(id: &str, epoch_s: i64) -> Option<(i32, bool, String)> {
    let raw = nv_intl_time_zone_offset(id, epoch_s as f64)?;
    let mut parts = raw.split('\x1f');
    let total_secs = parts.next()?.parse::<i32>().ok()?;
    if total_secs.abs() > 18 * 3_600 {
        return None;
    }
    let abbr = parts.next()?;
    let long_name = parts.next().unwrap_or("");
    let is_dst = if long_name.contains("Daylight") || long_name.contains("Summer") {
        true
    } else if long_name.contains("Standard") {
        false
    } else {
        let (year_i128, _, _) =
            crate::tz::civil_ymd_from_unix_days(i128::from(epoch_s.div_euclid(86_400)));
        let year = year_i128.clamp(1, 9_999) as i32;
        let mut owned_samples: Vec<(i32, String)> = Vec::with_capacity(4);
        for month in [1u8, 4u8, 7u8, 10u8] {
            if let Ok(d) = CalendarDate::new(year, month, 1)
                && let Some(r) =
                    nv_intl_time_zone_offset(id, (d.days_since_unix_epoch() * 86_400) as f64)
            {
                let mut it = r.split('\x1f');
                if let Some(sec) = it.next().and_then(|s| s.parse::<i32>().ok()) {
                    let _a = it.next();
                    let ln = it.next().unwrap_or("").to_owned();
                    owned_samples.push((sec, ln));
                }
            }
        }
        let borrowed: Vec<(i32, &str)> = owned_samples
            .iter()
            .map(|(off, ln)| (*off, ln.as_str()))
            .collect();
        crate::tz::classify_intl_dst(total_secs, long_name, &borrowed)
    };
    Some((total_secs, is_dst, abbr.to_owned()))
}

pub fn format_zoned_date_time(
    locale: &LocaleId,
    zdt: &ZonedDateTime,
    date_style: Option<DateStyle>,
    time_style: Option<TimeStyle>,
    show_time_zone: bool,
) -> Option<String> {
    if zdt.time_zone().fixed_offset_seconds().is_some() && !zdt.time_zone().is_utc() {
        return None;
    }
    let tag = locale.canonical_tag();
    let ds = date_style.map_or(-1i8, |d| d.as_u8() as i8);
    let ts = time_style.map_or(-1i8, |t| t.as_u8() as i8);
    let mut formatted = nv_intl_format_zoned(
        &tag,
        zdt.epoch_seconds() as f64,
        zdt.time_zone().as_str(),
        ds,
        ts,
        show_time_zone,
    )?;
    if show_time_zone && (date_style.is_some() || time_style.is_some()) {
        formatted.push(' ');
        formatted.push_str(zdt.abbreviation());
    }
    Some(formatted)
}

pub fn format_date_range(
    locale: &LocaleId,
    start: CalendarDate,
    end: CalendarDate,
    style: DateStyle,
) -> Option<String> {
    let tag = locale.canonical_tag();
    nv_intl_format_date_range(
        &tag,
        start.year,
        start.month,
        start.day,
        end.year,
        end.month,
        end.day,
        style.as_u8(),
    )
}

pub fn format_compact_number(
    locale: &LocaleId,
    value: f64,
    display: CompactDisplay,
) -> Option<String> {
    let tag = locale.canonical_tag();
    nv_intl_format_compact_number(&tag, value, display.as_intl_str())
}

pub fn format_compact_currency(
    locale: &LocaleId,
    amount: f64,
    currency: &str,
    display: CompactDisplay,
) -> Option<String> {
    let tag = locale.canonical_tag();
    nv_intl_format_compact_currency(&tag, amount, currency, display.as_intl_str())
}

pub fn format_duration(
    locale: &LocaleId,
    parts: DurationParts,
    style: DurationStyle,
) -> Option<String> {
    let tag = locale.canonical_tag();
    nv_intl_format_duration(
        &tag,
        style.as_intl_str(),
        parts.years as f64,
        parts.months as f64,
        parts.weeks as f64,
        parts.days as f64,
        parts.hours as f64,
        parts.minutes as f64,
        parts.seconds as f64,
        parts.milliseconds as f64,
    )
}

pub fn compare_localized(
    locale: &LocaleId,
    a: &str,
    b: &str,
    opts: CollationOptions,
) -> Option<Ordering> {
    let tag = locale.canonical_tag();
    let code = nv_intl_compare(
        &tag,
        a,
        b,
        opts.sensitivity.as_intl_str(),
        opts.numeric,
        opts.ignore_punctuation,
        opts.case_first.as_intl_str(),
    );
    match code {
        -1 => Some(Ordering::Less),
        0 => Some(Ordering::Equal),
        1 => Some(Ordering::Greater),
        _ => None,
    }
}
