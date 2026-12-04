//! Web DOM & SSR adapter for `nativeview-progress` (`WebTableSystem`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nativeview_abi::num::{format_f64, format_i64};
use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_progress::{Progress, ProgressRef};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot};

/// `WebTableSystem` plugin for [`Progress`] (`nv.progress`), syncing native `<progress>`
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
    fn slot(&self) -> TableSlot {
        Progress::slot()
    }

    fn priority(&self) -> u8 {
        115
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::STYLE
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("progress")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<Progress>(node) else {
            return;
        };
        let (max, val) = self.resolve_value_max(&row);
        let mut num = [0u8; 24];
        write_attr("max", format_f64(&mut num, f64::from(max)), out);
        if let Some(v) = val {
            write_attr("value", format_f64(&mut num, f64::from(v)), out);
        } else {
            write_attr("data-nv-progress-indeterminate", "1", out);
        }
        if row.has_timer_interval() {
            write_attr("data-nv-timer-start", format_i64(&mut num, row.timer_start_s()), out);
            write_attr("data-nv-timer-end", format_i64(&mut num, row.timer_end_s()), out);
        }
    }

    fn resolve_style(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
        let Some(row) = store.try_row::<Progress>(node) else {
            return;
        };
        let mut decls = String::new();
        Self::format_accent_css(row.tint(), &mut decls);
        if !decls.is_empty() {
            out.push_hashed_class_rule("nv-p-", decls);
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
        let mut num = [0u8; 24];
        ctx.set_attr(node, "max", format_f64(&mut num, f64::from(max)));

        if let Some(v) = val {
            ctx.set_attr(node, "value", format_f64(&mut num, f64::from(v)));
            ctx.remove_attr(node, "data-nv-progress-indeterminate");
        } else {
            ctx.remove_attr(node, "value");
            ctx.set_attr(node, "data-nv-progress-indeterminate", "1");
        }

        if row.has_timer_interval() {
            ctx.set_attr(node, "data-nv-timer-start", format_i64(&mut num, row.timer_start_s()));
            ctx.set_attr(node, "data-nv-timer-end", format_i64(&mut num, row.timer_end_s()));
        } else {
            ctx.remove_attr(node, "data-nv-timer-start");
            ctx.remove_attr(node, "data-nv-timer-end");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_store::ChangeSet;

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
        assert!(html.contains("data-nv-progress-indeterminate=\"1\""), "{html}");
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
        assert!(attrs.iter().any(|(k, v)| k == "data-nv-progress-indeterminate" && v == "1"));
    }

    #[test]
    fn progress_web_guards_degenerate_totals_normalizes_neg_zero_and_handles_counts_down() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let zero_total = tx.create();
        let neg_total = tx.create();
        let nan_total = tx.create();
        let neg_zero = tx.create();
        let cd_det = tx.create();
        let cd_timer = tx.create();

        tx.edit::<Progress>(zero_total).value(50.0).total(0.0);
        tx.edit::<Progress>(neg_total).value(50.0).total(-10.0);
        tx.edit::<Progress>(nan_total).value(50.0).total(f32::NAN);
        tx.edit::<Progress>(neg_zero).value(-0.0).total(100.0);
        tx.edit::<Progress>(cd_det)
            .value(25.0)
            .total(100.0)
            .counts_down(true);
        tx.edit::<Progress>(cd_timer)
            .timer_start_s(1000)
            .timer_end_s(1200)
            .counts_down(true);
        tx.set_children(
            NodeId::ROOT,
            &[zero_total, neg_total, nan_total, neg_zero, cd_det, cd_timer],
        );
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ProgressWebSystem::with_fixed_now(1050));
        let html = web.render_html(&store);
        assert!(!html.contains("value=\"-0\""), "must never emit -0: {html}");
        assert!(html.contains("max=\"100\" value=\"75\""), "counts_down determinate: {html}");
        assert!(html.contains("max=\"1\" value=\"0.75\""), "counts_down timer at 25% elapsed: {html}");

        web.commit(&store, &changes).expect("commit");
        for degenerate in [zero_total, neg_total, nan_total] {
            let attrs = web.renderer().plugin_attrs(degenerate);
            assert!(attrs.iter().any(|(k, v)| k == "max" && v == "1"), "{attrs:?}");
            assert!(attrs.iter().any(|(k, v)| k == "value" && v == "0"), "{attrs:?}");
        }
        let nz_attrs = web.renderer().plugin_attrs(neg_zero);
        assert!(nz_attrs.iter().any(|(k, v)| k == "value" && v == "0"), "{nz_attrs:?}");
    }

    #[test]
    fn progress_web_tint_uses_class_rule_and_diffs_across_polarities() {
        use nativeview_backend_web::ssr_variants::ssr_style_overrides;
        use nativeview_backend_web::WebTableRegistry;

        let make = |tint: Option<Rgba>| {
            let mut s = NodeStore::new();
            let mut tx = s.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Progress>(n).value(50.0).total(100.0).tint(tint);
            tx.commit_into(&mut ChangeSet::default());
            s
        };
        let dark = make(Some(Rgba::rgb(56, 189, 248)));
        let light = make(Some(Rgba::rgb(2, 132, 199)));

        let mut web = WebBackend::new();
        web.register_table_system(ProgressWebSystem::with_fixed_now(1050));
        let ssr = web.render_ssr(&dark);
        assert!(!ssr.html.contains("style=\""), "tint must live in CSS class, not inline style: {}", ssr.html);
        assert!(ssr.style_css.contains("--nv-progress-tint:#38bdf8;"), "{}", ssr.style_css);
        assert!(ssr.style_css.contains("accent-color:var(--nv-progress-tint);"), "{}", ssr.style_css);

        let mut reg = WebTableRegistry::new();
        reg.register(ProgressWebSystem::with_fixed_now(1050));
        let overrides = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
        assert_eq!(overrides.len(), 1, "{overrides:?}");
        let expected_prefix = match nativeview_backend_web::CssClassNaming::default() {
            nativeview_backend_web::CssClassNaming::Readable => ".nv-p-",
            nativeview_backend_web::CssClassNaming::Compact => "._p",
        };
        assert!(overrides[0].selector.starts_with(expected_prefix), "{overrides:?}");
        assert_eq!(overrides[0].declarations, "--nv-progress-tint:#0284c7;");
    }
}
