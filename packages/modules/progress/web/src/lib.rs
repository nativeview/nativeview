//! Web DOM & SSR adapter for `nativeview-progress` (`WebTableSystem`).
//!
//! For standalone `nv.progress` nodes (`!has_visual_children`), renders a native `<progress>`
//! element with `max` / `value` (omitting `value` for native indeterminate animation), timer
//! interval sync, `@layer nv-base` default styling strictly below user `TypedStyle` (`@layer nv-s`),
//! and `--nv-progress-tint` / `accent-color` class rules that diff cleanly across dark/light SSR
//! polarities. Defers tag and base styling when visual children exist.
//!
//! For deterministic SSR output and tests, register
//! [`ProgressWebSystem::with_fixed_now`] instead, which pins the clock timer-interval rows read.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_progress_web::register(web.table_registry_mut());
//! ```

#![warn(missing_docs)]

use nativeview_abi::ColorRgba;
use nativeview_abi::num::{format_f64, format_i64};
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_progress::{Progress, ProgressRef};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot};
use nativeview_tables::tables::has_visual_children;

/// Static `@layer nv-base` class name for standalone `<progress>` elements.
pub const PROGRESS_BASE_CLASS: &str = "nv-progress";
/// Static `@layer nv-base` CSS declarations for standalone `<progress>` (strictly below `@layer nv-s`).
pub const PROGRESS_BASE_CSS: &str = "display:block;width:120px;height:8px;margin:0;appearance:auto;";

const PROG_VALUE_MASK: u32 = (1u32 << Progress::VALUE.word())
    | (1u32 << Progress::TOTAL.word())
    | (1u32 << Progress::INDETERMINATE.word())
    | (1u32 << Progress::COUNTS_DOWN.word())
    | (1u32 << Progress::TIMER_START_S.word())
    | (1u32 << (Progress::TIMER_START_S.word() + 1))
    | (1u32 << Progress::TIMER_END_S.word())
    | (1u32 << (Progress::TIMER_END_S.word() + 1));

const PROG_TIMER_MASK: u32 = (1u32 << Progress::INDETERMINATE.word())
    | (1u32 << Progress::TIMER_START_S.word())
    | (1u32 << (Progress::TIMER_START_S.word() + 1))
    | (1u32 << Progress::TIMER_END_S.word())
    | (1u32 << (Progress::TIMER_END_S.word() + 1));

/// [`WebTableSystem`] plugin for [`Progress`] (`nv.progress`), syncing native `<progress>`
/// elements across SSR and live DOM.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProgressWebSystem {
    fixed_now_s: Option<i64>,
}

impl ProgressWebSystem {
    /// Creates a plugin using the platform wall clock for timer-interval progress bars.
    #[inline]
    pub const fn new() -> Self {
        Self { fixed_now_s: None }
    }

    /// Creates a plugin pinned to `epoch_s` for deterministic SSR and tests.
    #[inline]
    pub const fn with_fixed_now(epoch_s: i64) -> Self {
        Self {
            fixed_now_s: Some(epoch_s),
        }
    }

    #[inline]
    fn resolve_now_s(&self) -> i64 {
        if let Some(fixed) = self.fixed_now_s {
            return fixed;
        }
        #[cfg(target_arch = "wasm32")]
        {
            (js_sys::Date::now() / 1000.0) as i64
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64)
        }
    }

    /// Returns `(max, Option<value>)` matching HTML `<progress>` validity rules and
    /// `Progress::compute_fraction` semantics (degenerate `total <= 0.0` / non-finite -> `(1.0, Some(0.0))`).
    fn resolve_value_max(&self, row: &ProgressRef<'_>) -> (f32, Option<f32>) {
        let total = row.total();
        if row.indeterminate() {
            let max = if total.is_finite() && total > 0.0 {
                total
            } else {
                1.0
            };
            return (max, None);
        }
        if row.has_timer_interval() {
            let frac = row.fraction_at(self.resolve_now_s()).unwrap_or(0.0);
            return (1.0, Some(if frac == 0.0 { 0.0 } else { frac }));
        }
        if !total.is_finite() || total <= 0.0 {
            return (1.0, Some(0.0));
        }
        let value = row.value();
        if !value.is_finite() {
            return (total, Some(0.0));
        }
        let clamped = value.clamp(0.0, total);
        let resolved = if row.counts_down() {
            (total - clamped).clamp(0.0, total)
        } else {
            clamped
        };
        (total, Some(if resolved == 0.0 { 0.0 } else { resolved }))
    }

    fn format_accent_css(tint: Option<Rgba>, out: &mut String) {
        let Some(c) = tint else {
            return;
        };
        out.push_str("--nv-progress-tint:");
        ColorRgba::from(c).write_css(out);
        out.push_str(";accent-color:var(--nv-progress-tint);");
    }
}

impl WebTableSystem for ProgressWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Progress::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        115
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::STYLE
    }

    #[inline]
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        (!has_visual_children(store, node)).then_some("progress")
    }

    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        tag: &str,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Progress>(node) else {
            return;
        };
        let is_progress = tag.eq_ignore_ascii_case("progress");
        let (max, val) = self.resolve_value_max(&row);
        let mut num = [0u8; 24];
        if is_progress {
            write_attr("max", format_f64(&mut num, f64::from(max)), out);
            if let Some(v) = val {
                write_attr("value", format_f64(&mut num, f64::from(v)), out);
            } else {
                write_attr("data-nv-progress-indeterminate", "1", out);
            }
        } else if val.is_none() {
            write_attr("data-nv-progress-indeterminate", "1", out);
        }
        if row.has_timer_interval() {
            write_attr(
                "data-nv-timer-start",
                format_i64(&mut num, row.timer_start_s()),
                out,
            );
            write_attr(
                "data-nv-timer-end",
                format_i64(&mut num, row.timer_end_s()),
                out,
            );
        }
    }

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        if has_visual_children(store, node) {
            return;
        }
        let Some(row) = store.try_row::<Progress>(node) else {
            return;
        };
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(64);
            Self::format_accent_css(Some(tint), &mut decls);
            out.push_hashed_base_class_rule("nv-p-", decls);
        }
        out.push_base_class_rule(PROGRESS_BASE_CLASS, PROGRESS_BASE_CSS);
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Progress>(node) else {
            return;
        };
        // `dirty_words == 0` occurs when `ProgressTickHook` marks timer rows paint-dirty.
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX || dirty_words == 0;
        let is_progress = ctx.resolved_tag(store, node).eq_ignore_ascii_case("progress");
        let mut num = [0u8; 24];

        if sync_all || (dirty_words & PROG_VALUE_MASK) != 0 {
            let (max, val) = self.resolve_value_max(&row);
            if is_progress {
                ctx.set_attr(node, "max", format_f64(&mut num, f64::from(max)));
                if let Some(v) = val {
                    ctx.set_attr(node, "value", format_f64(&mut num, f64::from(v)));
                    ctx.remove_attr(node, "data-nv-progress-indeterminate");
                } else {
                    ctx.remove_attr(node, "value");
                    ctx.set_attr(node, "data-nv-progress-indeterminate", "1");
                }
            } else {
                ctx.remove_attr(node, "max");
                ctx.remove_attr(node, "value");
                if val.is_none() {
                    ctx.set_attr(node, "data-nv-progress-indeterminate", "1");
                } else {
                    ctx.remove_attr(node, "data-nv-progress-indeterminate");
                }
            }
        }

        if sync_all || (dirty_words & PROG_TIMER_MASK) != 0 {
            if row.has_timer_interval() {
                ctx.set_attr(
                    node,
                    "data-nv-timer-start",
                    format_i64(&mut num, row.timer_start_s()),
                );
                ctx.set_attr(
                    node,
                    "data-nv-timer-end",
                    format_i64(&mut num, row.timer_end_s()),
                );
            } else {
                ctx.remove_attr(node, "data-nv-timer-start");
                ctx.remove_attr(node, "data-nv-timer-end");
            }
        }
    }
}

/// Registers [`ProgressWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(ProgressWebSystem::new());
}

#[cfg(test)]
mod tests;
