//! Web DOM & SSR adapter for `nve-progress` (`WebTableSystem`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt::Write as _;

use nve_backend_web::html::write_attr;
use nve_backend_web::{WebSystemCommitCtx, WebTableSystem};
use nve_progress::{Progress, ProgressRef};
use nve_store::{NodeId, NodeStore, NveTable, Rgba, TableSlot};

/// `WebTableSystem` plugin for [`Progress`] (`nve.progress`), syncing native `<progress>`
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

    /// Returns `(max, Option<value>)` matching HTML `<progress>` validity rules.
    fn resolve_value_max(&self, row: &ProgressRef<'_>) -> (f32, Option<f32>) {
        if row.indeterminate() {
            let max = if row.total().is_finite() && row.total() > 0.0 {
                row.total()
            } else {
                1.0
            };
            return (max, None);
        }
        if row.has_timer_interval() {
            let frac = row.fraction_at(self.resolve_now_s()).unwrap_or(0.0);
            return (1.0, Some(frac));
        }
        let max = if row.total().is_finite() && row.total() > 0.0 {
            row.total()
        } else {
            1.0
        };
        let val = if row.value().is_finite() {
            row.value().clamp(0.0, max)
        } else {
            0.0
        };
        (max, Some(val))
    }

    fn format_accent_css(tint: Option<Rgba>, out: &mut String) {
        if let Some(c) = tint {
            let a = f32::from(c.a()) / 255.0;
            let _ = write!(out, "accent-color:rgba({},{},{},{a:.3});", c.r(), c.g(), c.b());
        }
    }
}

impl WebTableSystem for ProgressWebSystem {
    fn slot(&self) -> TableSlot {
        Progress::slot()
    }

    fn priority(&self) -> u8 {
        115
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("progress")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<Progress>(node) else {
            return;
        };
        let (max, val) = self.resolve_value_max(&row);
        let mut buf = String::with_capacity(20);
        let _ = write!(buf, "{max}");
        write_attr("max", &buf, out);
        if let Some(v) = val {
            buf.clear();
            let _ = write!(buf, "{v}");
            write_attr("value", &buf, out);
        } else {
            write_attr("data-nve-progress-indeterminate", "1", out);
        }
        if row.has_timer_interval() {
            buf.clear();
            let _ = write!(buf, "{}", row.timer_start_s());
            write_attr("data-nve-timer-start", &buf, out);
            buf.clear();
            let _ = write!(buf, "{}", row.timer_end_s());
            write_attr("data-nve-timer-end", &buf, out);
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if let Some(row) = store.try_row::<Progress>(node) {
            Self::format_accent_css(row.tint(), out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Progress>(node) else {
            return;
        };
        let (max, val) = self.resolve_value_max(&row);
        let mut buf = String::with_capacity(20);
        let _ = write!(buf, "{max}");
        ctx.set_attr(node, "max", &buf);

        if let Some(v) = val {
            buf.clear();
            let _ = write!(buf, "{v}");
            ctx.set_attr(node, "value", &buf);
            ctx.remove_attr(node, "data-nve-progress-indeterminate");
        } else {
            ctx.remove_attr(node, "value");
            ctx.set_attr(node, "data-nve-progress-indeterminate", "1");
        }

        if row.has_timer_interval() {
            buf.clear();
            let _ = write!(buf, "{}", row.timer_start_s());
            ctx.set_attr(node, "data-nve-timer-start", &buf);
            buf.clear();
            let _ = write!(buf, "{}", row.timer_end_s());
            ctx.set_attr(node, "data-nve-timer-end", &buf);
        } else {
            ctx.remove_attr(node, "data-nve-timer-start");
            ctx.remove_attr(node, "data-nve-timer-end");
        }

        let mut css = String::new();
        Self::format_accent_css(row.tint(), &mut css);
        ctx.set_inline_css(node, css);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_web::WebBackend;
    use nve_engine::StoreBackend;
    use nve_store::ChangeSet;

    #[test]
    fn progress_web_syncs_determinate_timer_and_indeterminate_attrs() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let det = tx.create();
        let indet = tx.create();
        let timer = tx.create();
        tx.edit::<Progress>(det).value(40.0).total(100.0);
        tx.edit::<Progress>(indet).value(50.0).total(100.0).indeterminate(true);
        tx.edit::<Progress>(timer).timer_start_s(1000).timer_end_s(1200);
        tx.set_children(NodeId::ROOT, &[det, indet, timer]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ProgressWebSystem::with_fixed_now(1050));
        let html = web.render_html(&store);
        assert!(html.contains("<progress"), "{html}");
        assert!(html.contains("max=\"100\" value=\"40\""), "{html}");
        assert!(html.contains("data-nve-progress-indeterminate=\"1\""), "{html}");
        assert!(html.contains("max=\"1\" value=\"0.25\""), "timer interval at 25%: {html}");

        // Live commit: switching determinate -> indeterminate removes `value` attribute.
        web.commit(&store, &changes).expect("commit");
        assert!(web
            .renderer()
            .plugin_attrs(det)
            .iter()
            .any(|(k, v)| k == "value" && v == "40"));

        let mut tx2 = store.tx();
        tx2.edit::<Progress>(det).indeterminate(true);
        let mut changes2 = ChangeSet::default();
        tx2.commit_into(&mut changes2);
        web.commit(&store, &changes2).expect("commit indeterminate");
        let attrs = web.renderer().plugin_attrs(det);
        assert!(!attrs.iter().any(|(k, _)| k == "value"), "indeterminate must remove value attr");
        assert!(attrs.iter().any(|(k, v)| k == "data-nve-progress-indeterminate" && v == "1"));
    }
}
