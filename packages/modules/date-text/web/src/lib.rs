//! Web DOM & SSR adapter for `nativeview-date-text` (`WebTableSystem`).

use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_date_text::{write_iso8601_utc, DateText, StackTextBuf};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

#[cfg(any(target_arch = "wasm32", test))]
mod live;
#[cfg(target_arch = "wasm32")]
mod ticker;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
const _nvDtTzCache = new Map();
function _nvDtDtf(key, factory) {
  let v = _nvDtTzCache.get(key);
  if (!v) {
    if (_nvDtTzCache.size >= 64) _nvDtTzCache.clear();
    v = factory();
    _nvDtTzCache.set(key, v);
  }
  return v;
}
function _nvDtOffsetParts(s, tzOpt, ms, withShort) {
  const d = new Date(ms);
  if (tzOpt === undefined) {
    const offSec = -Math.round(d.getTimezoneOffset() * 60);
    if (!Number.isFinite(offSec) || Math.abs(offSec) > 18 * 3600) return null;
    if (!withShort) return { offSec, abbr: "" };
    const dtf = _nvDtDtf("ls|__local__", () => new Intl.DateTimeFormat("en-US", { timeZoneName: "short" }));
    const parts = dtf.formatToParts(d);
    let abbr = "";
    for (let i = 0; i < parts.length; i++) {
      if (parts[i].type === "timeZoneName" && parts[i].value) { abbr = parts[i].value; break; }
    }
    return { offSec, abbr };
  }
  const dtf = _nvDtDtf((withShort ? "s|" : "o|") + s, () => new Intl.DateTimeFormat("en-US", {
    timeZone: s, era: "short", year: "numeric", month: "2-digit", day: "2-digit",
    hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23",
    ...(withShort ? { timeZoneName: "short" } : {}),
  }));
  const parts = dtf.formatToParts(d);
  let y = 1970, mo = 1, day = 1, h = 0, mi = 0, sec = 0, abbr = "", isBce = false;
  for (let i = 0; i < parts.length; i++) {
    const p = parts[i];
    if (p.type === "era" && p.value && p.value.indexOf("B") >= 0) isBce = true;
    else if (p.type === "year") y = parseInt(p.value, 10);
    else if (p.type === "month") mo = parseInt(p.value, 10);
    else if (p.type === "day") day = parseInt(p.value, 10);
    else if (p.type === "hour") h = parseInt(p.value, 10) % 24;
    else if (p.type === "minute") mi = parseInt(p.value, 10);
    else if (p.type === "second") sec = parseInt(p.value, 10);
    else if (p.type === "timeZoneName" && p.value) abbr = p.value;
  }
  if (isBce) y = 1 - y;
  const asUtc = new Date(0);
  asUtc.setUTCFullYear(y, mo - 1, day);
  asUtc.setUTCHours(h, mi, sec, 0);
  const offSec = Math.round((asUtc.getTime() - ms) / 1000);
  if (!Number.isFinite(offSec) || Math.abs(offSec) > 18 * 3600) return null;
  return { offSec, abbr };
}
export function nv_date_text_resolve_tz_offset_secs(tz, epochS) {
  try {
    const s = (tz || "").trim();
    if (!s || s.toUpperCase() === "UTC" || s.toUpperCase() === "Z") return Number.NaN;
    const low = s.toLowerCase();
    const ms = Number(epochS) * 1000;
    if (!Number.isFinite(ms) || Math.abs(ms) > 8.64e15) return Number.NaN;
    const tzOpt = (low === "local" || low === "system") ? undefined : s;
    const res = _nvDtOffsetParts(s, tzOpt, ms, false);
    return res ? res.offSec : Number.NaN;
  } catch {
    return Number.NaN;
  }
}
export function nv_date_text_resolve_tz_info(tz, epochS) {
  try {
    const s = (tz || "").trim();
    if (!s || s.toUpperCase() === "UTC" || s.toUpperCase() === "Z") return undefined;
    const low = s.toLowerCase();
    const ms = Number(epochS) * 1000;
    if (!Number.isFinite(ms) || Math.abs(ms) > 8.64e15) return undefined;
    const tzOpt = (low === "local" || low === "system") ? undefined : s;
    const res = _nvDtOffsetParts(s, tzOpt, ms, true);
    if (!res) return undefined;
    let longName = "";
    try {
      const ldtf = _nvDtDtf("l|" + (tzOpt ?? "__local__"), () =>
        new Intl.DateTimeFormat("en-US", { timeZone: tzOpt, timeZoneName: "long" })
      );
      const lp = ldtf.formatToParts(new Date(ms));
      for (let i = 0; i < lp.length; i++) {
        if (lp[i].type === "timeZoneName" && lp[i].value) {
          longName = lp[i].value;
          break;
        }
      }
    } catch {}
    return res.offSec + "\x1f" + res.abbr + "\x1f" + longName;
  } catch {
    return undefined;
  }
}
"#)]
extern "C" {
    fn nv_date_text_resolve_tz_offset_secs(tz: &str, epoch_s: f64) -> f64;
    fn nv_date_text_resolve_tz_info(tz: &str, epoch_s: f64) -> Option<String>;
}

#[cfg(target_arch = "wasm32")]
fn resolve_browser_tz_offset_secs(tz: &str, epoch_s: i64) -> Option<i32> {
    let raw = nv_date_text_resolve_tz_offset_secs(tz, epoch_s as f64);
    if !raw.is_finite() {
        return None;
    }
    let secs = raw as i32;
    (secs.abs() <= 18 * 3_600).then_some(secs)
}

#[cfg(target_arch = "wasm32")]
fn resolve_browser_tz_rich(tz: &str, epoch_s: i64) -> Option<nativeview_date_text::ResolvedOffset> {
    let raw = nv_date_text_resolve_tz_info(tz, epoch_s as f64)?;
    let mut parts = raw.split('\x1f');
    let off = parts.next()?.parse::<i32>().ok()?;
    if off.abs() > 18 * 3_600 {
        return None;
    }
    let abbr = parts.next().unwrap_or("");
    let long_name = parts.next().unwrap_or("");
    let is_dst = if long_name.contains("Daylight") || long_name.contains("Summer") {
        true
    } else if long_name.contains("Standard") {
        false
    } else {
        let (year, _, _, _, _, _) = nativeview_date_text::utc_components(epoch_s);
        let yr = year.clamp(1, 9_999);
        let mut owned: Vec<(i32, String)> = Vec::with_capacity(4);
        // Exact calendar quarter starts (`Jan 1`, `Apr 1`, `Jul 1`, `Oct 1`), matching leap years.
        for month in [1i64, 4, 7, 10] {
            let y = yr - i64::from(month <= 2);
            let era = y.div_euclid(400);
            let yoe = y - era * 400;
            let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5;
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            let s_ep = (era * 146_097 + doe - 719_468) * 86_400;
            if let Some(r) = nv_date_text_resolve_tz_info(tz, s_ep as f64) {
                let mut it = r.split('\x1f');
                if let Some(sec) = it.next().and_then(|v| v.parse::<i32>().ok()) {
                    let _a = it.next();
                    let ln = it.next().unwrap_or("").to_owned();
                    owned.push((sec, ln));
                }
            }
        }
        let borrowed: Vec<(i32, &str)> = owned.iter().map(|(o, s)| (*o, s.as_str())).collect();
        nativeview_date_text::classify_intl_dst(off, long_name, &borrowed)
    };
    Some(nativeview_date_text::ResolvedOffset::from_static(off, is_dst, abbr))
}

#[cfg(target_arch = "wasm32")]
static NEXT_SYSTEM_ID: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);

/// `WebTableSystem` plugin for [`DateText`] (`nv.date_text`), rendering semantic
/// `<time datetime="...">` elements across SSR and live DOM.
///
/// In the browser the text follows the clock on its own: one timer for the page wakes when the
/// next text changes and stops once none can change anymore.
#[derive(Debug, Clone)]
pub struct DateTextWebSystem {
    pinned_epoch_s: Option<i64>,
    /// Node IDs repeat between surfaces; this tells their live texts apart.
    #[cfg(target_arch = "wasm32")]
    id: u64,
}

impl Default for DateTextWebSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl DateTextWebSystem {
    /// Creates a plugin that shows and follows the wall clock.
    #[must_use]
    pub fn new() -> Self {
        Self::at(None)
    }

    /// Creates a plugin pinned to `epoch_s` for deterministic SSR and tests: its text does not tick.
    #[must_use]
    pub fn with_fixed_now(epoch_s: i64) -> Self {
        Self::at(Some(epoch_s))
    }

    fn at(pinned_epoch_s: Option<i64>) -> Self {
        #[cfg(target_arch = "wasm32")]
        nativeview_date_text::register_wasm_time_zone_resolver(
            nativeview_date_text::WasmTimeZoneResolver {
                offset_seconds: resolve_browser_tz_offset_secs,
                rich: resolve_browser_tz_rich,
            },
        );
        Self {
            pinned_epoch_s,
            #[cfg(target_arch = "wasm32")]
            id: NEXT_SYSTEM_ID.fetch_add(1, core::sync::atomic::Ordering::Relaxed),
        }
    }

    fn sample_clock(&self) -> i64 {
        self.pinned_epoch_s.unwrap_or_else(|| {
            #[cfg(target_arch = "wasm32")]
            {
                ticker::now_ms().div_euclid(1_000)
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |dur| dur.as_secs() as i64)
            }
        })
    }

    /// Shows the current text on `el` and keeps it current. The commit compares with the text it
    /// wrote last, not with what the timer wrote since, so the text is written here again.
    #[cfg(target_arch = "wasm32")]
    fn follow(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        let Some(row) = store.try_row::<DateText>(node) else {
            return ticker::forget(self.id, node);
        };
        if self.pinned_epoch_s.is_some() {
            return;
        }
        let now_ms = ticker::now_ms();
        // `resolve_str` resolves independent browser offsets per instant via `register_wasm_time_zone_resolver`
        // and preserves arbitrarily long borrowed `active_fallback()` strings without truncation.
        el.set_text_content(Some(row.resolve_str(now_ms.div_euclid(1_000), &mut StackTextBuf::new())));
        ticker::follow(self.id, node, el, row, now_ms);
    }
}

impl WebTableSystem for DateTextWebSystem {
    fn slot(&self) -> TableSlot {
        DateText::slot()
    }

    fn priority(&self) -> u8 {
        115
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_INNER | WebTableCaps::REMOVE_NODE
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("time")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<DateText>(node) else {
            return;
        };
        write_attr("data-nv-date-mode", row.mode().as_str(), out);
        if row.relative_style() != nativeview_date_text::RelativeTimestampStyle::Compact {
            write_attr("data-nv-relative-style", row.relative_style().as_str(), out);
        }
        if !row.time_zone().is_empty() {
            write_attr("data-nv-date-tz", row.time_zone(), out);
        }
        if !row.locale().is_empty() {
            write_attr("data-nv-date-locale", row.locale(), out);
        }
        if let Some(epoch_s) = row.datetime_epoch_s() {
            let mut iso = StackTextBuf::new();
            write_iso8601_utc(epoch_s, &mut iso);
            write_attr("datetime", iso.as_str(), out);
            let mut tip = StackTextBuf::new();
            if let Some(tooltip) = row.resolve_tooltip_str(&mut tip) {
                write_attr("title", tooltip, out);
            }
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
        let Some(row) = store.try_row::<DateText>(node) else {
            return false;
        };
        let mut stack = StackTextBuf::new();
        let text = row.resolve_str(self.sample_clock(), &mut stack);
        push_text_escaped(text, out);
        true
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<DateText>(node) else {
            return;
        };
        ctx.set_attr(node, "data-nv-date-mode", row.mode().as_str());
        if row.relative_style() != nativeview_date_text::RelativeTimestampStyle::Compact {
            ctx.set_attr(node, "data-nv-relative-style", row.relative_style().as_str());
        } else {
            ctx.remove_attr(node, "data-nv-relative-style");
        }
        if !row.time_zone().is_empty() {
            ctx.set_attr(node, "data-nv-date-tz", row.time_zone());
        } else {
            ctx.remove_attr(node, "data-nv-date-tz");
        }
        if !row.locale().is_empty() {
            ctx.set_attr(node, "data-nv-date-locale", row.locale());
        } else {
            ctx.remove_attr(node, "data-nv-date-locale");
        }
        let mut stack = StackTextBuf::new();
        if let Some(epoch_s) = row.datetime_epoch_s() {
            write_iso8601_utc(epoch_s, &mut stack);
            ctx.set_attr(node, "datetime", stack.as_str());
            if let Some(tooltip) = row.resolve_tooltip_str(&mut stack) {
                ctx.set_attr(node, "title", tooltip);
            }
        } else {
            ctx.remove_attr(node, "datetime");
            ctx.remove_attr(node, "title");
        }
        let text = row.resolve_str(self.sample_clock(), &mut stack);
        let mut escaped = String::with_capacity(text.len());
        push_text_escaped(text, &mut escaped);
        ctx.set_inner_html(node, escaped);
        ctx.request_connected_sync(node);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        self.follow(store, node, el);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, _tag: &str, el: &web_sys::Element) {
        self.follow(store, node, el);
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        ticker::forget(self.id, _node);
    }

    fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        ticker::forget_all(self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_date_text::DateTextMode;
    use nativeview_engine::StoreBackend;
    use nativeview_store::ChangeSet;

    #[test]
    fn date_text_web_renders_time_element_with_iso_datetime_and_escaped_fallback() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let countdown = tx.create();
        let fallback_only = tx.create();
        tx.edit::<DateText>(countdown)
            .start_epoch_s(1_709_215_509)
            .target_epoch_s(1_709_215_599)
            .mode(DateTextMode::BoundedCountdown);
        tx.edit::<DateText>(fallback_only)
            .mode(DateTextMode::Timer)
            .fallback("<pending>");
        tx.set_children(NodeId::ROOT, &[countdown, fallback_only]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(DateTextWebSystem::with_fixed_now(1_709_215_539));
        let html = web.render_html(&store);
        assert!(html.contains("<time"), "{html}");
        assert!(html.contains("datetime=\"2024-02-29T14:06:39Z\""), "{html}");
        assert!(html.contains(">1:00</time>"), "{html}");
        assert!(html.contains("&lt;pending&gt;</time>"), "escapes fallback text: {html}");

        web.commit(&store, &changes).expect("commit");
        assert_eq!(web.renderer().plugin_inner_html(countdown), Some("1:00"));
        assert_eq!(
            web.renderer().plugin_inner_html(fallback_only),
            Some("&lt;pending&gt;")
        );
    }

    #[test]
    fn date_text_web_renders_natural_relative_timezone_and_hover_tooltip() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let rel = tx.create();
        // 2026-06-15T12:30:00Z = 1_781_526_600
        tx.edit::<DateText>(rel)
            .target_epoch_s(1_781_526_600)
            .mode(DateTextMode::Relative)
            .relative_style(nativeview_date_text::RelativeTimestampStyle::Natural)
            .time_zone("Europe/Berlin")
            .locale("en-US");
        tx.set_children(NodeId::ROOT, &[rel]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(DateTextWebSystem::with_fixed_now(1_781_526_600));
        let html = web.render_html(&store);
        assert!(html.contains("data-nv-relative-style=\"natural\""), "{html}");
        assert!(html.contains("data-nv-date-tz=\"Europe/Berlin\""), "{html}");
        assert!(
            html.contains("title=\"Jun 15, 2026, 14:30:00 CEST (2026-06-15 12:30:00 UTC)\""),
            "{html}"
        );
        assert!(html.contains(">just now</time>"), "{html}");
    }
}
