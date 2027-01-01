//! Web DOM & SSR adapter for `nativeview-gauge` (`WebTableSystem`).

use core::fmt::Write as _;

use nativeview_abi::num::format_f64;
use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_gauge::{Gauge, GaugeRef};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::Accessibility;

/// Radius of the circular ring inside the `0 0 36 36` SVG viewBox.
const RING_RADIUS: f32 = 15.0;
/// Circumference `2 * pi * 15.0`.
const RING_CIRCUMFERENCE: f32 = 2.0 * core::f32::consts::PI * RING_RADIUS;

/// Static `@layer nv-base` class for linear `<meter>` gauges (strictly below `@layer nv-s`).
const LINEAR_BASE_CLASS: &str = "nv-gauge-lin";
const LINEAR_BASE_CSS: &str = "display:block;height:8px;margin:0;vertical-align:middle;border:0 solid transparent;background:color-mix(in srgb,var(--nv-gauge-tint,currentColor) 20%,transparent);border-radius:9999px;overflow:hidden;";
const RING_SVG_RULES: [(&str, &str); 5] = [
    (
        "nv-gauge-ring-svg",
        "svg.nv-gauge-ring{display:block;}",
    ),
    (
        "nv-gauge-ring-fc-root",
        "@media (forced-colors:active){svg.nv-gauge-ring{forced-color-adjust:none;color:CanvasText;}}",
    ),
    (
        "nv-gauge-ring-fc-track",
        "@media (forced-colors:active){svg.nv-gauge-ring .nv-gauge-track{stroke:CanvasText;stroke-opacity:1;stroke-width:1.5;}}",
    ),
    (
        "nv-gauge-ring-fc-arc",
        "@media (forced-colors:active){svg.nv-gauge-ring .nv-gauge-arc{stroke:Highlight;stroke-width:4;}}",
    ),
    (
        "nv-gauge-ring-fc-label",
        "@media (forced-colors:active){svg.nv-gauge-ring .nv-gauge-label{fill:CanvasText;}}",
    ),
];
const LINEAR_PSEUDO_RULES: [(&str, &str); 11] = [
    (
        "nv-gauge-wk-inner",
        "meter.nv-gauge-lin::-webkit-meter-inner-element{border-radius:inherit;}",
    ),
    (
        "nv-gauge-wk-bar",
        "meter.nv-gauge-lin::-webkit-meter-bar{height:100%;background:transparent;border:0;border-radius:inherit;}",
    ),
    (
        "nv-gauge-wk-opt",
        "meter.nv-gauge-lin::-webkit-meter-optimum-value{height:100%;background:var(--nv-gauge-tint,currentColor);border-radius:inherit;}",
    ),
    (
        "nv-gauge-wk-sub",
        "meter.nv-gauge-lin::-webkit-meter-suboptimum-value{height:100%;background:var(--nv-gauge-tint,currentColor);border-radius:inherit;}",
    ),
    (
        "nv-gauge-wk-low",
        "meter.nv-gauge-lin::-webkit-meter-even-less-good-value{height:100%;background:var(--nv-gauge-tint,currentColor);border-radius:inherit;}",
    ),
    (
        "nv-gauge-moz-bar",
        "meter.nv-gauge-lin::-moz-meter-bar{height:100%;background:var(--nv-gauge-tint,currentColor);border-radius:inherit;}",
    ),
    (
        "nv-gauge-fc-track",
        "@media (forced-colors:active){meter.nv-gauge-lin{border:1px solid CanvasText;background:Canvas;forced-color-adjust:none;}}",
    ),
    (
        "nv-gauge-fc-wk-opt",
        "@media (forced-colors:active){meter.nv-gauge-lin::-webkit-meter-optimum-value{background:Highlight;}}",
    ),
    (
        "nv-gauge-fc-wk-sub",
        "@media (forced-colors:active){meter.nv-gauge-lin::-webkit-meter-suboptimum-value{background:Highlight;}}",
    ),
    (
        "nv-gauge-fc-wk-low",
        "@media (forced-colors:active){meter.nv-gauge-lin::-webkit-meter-even-less-good-value{background:Highlight;}}",
    ),
    (
        "nv-gauge-fc-moz-bar",
        "@media (forced-colors:active){meter.nv-gauge-lin::-moz-meter-bar{background:Highlight;}}",
    ),
];

/// Core `Accessibility` ownership flags shared identically by SSR and live DOM commits.
struct CoreGaugeAria {
    role: bool,
    value_min: bool,
    value_max: bool,
    value_now: bool,
    label: bool,
    value_text: bool,
}

impl CoreGaugeAria {
    #[inline]
    fn resolve(store: &NodeStore, node: NodeId) -> Self {
        let a11y = (node != NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        Self {
            role: a11y.as_ref().and_then(|a| a.role()).is_some(),
            value_min: a11y
                .as_ref()
                .and_then(|a| a.value_min())
                .is_some_and(f32::is_finite),
            value_max: a11y
                .as_ref()
                .and_then(|a| a.value_max())
                .is_some_and(f32::is_finite),
            value_now: a11y
                .as_ref()
                .and_then(|a| a.value_now())
                .is_some_and(f32::is_finite),
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
            value_text: a11y.as_ref().is_some_and(|a| !a.value_text().is_empty()),
        }
    }
}

/// `WebTableSystem` plugin for [`Gauge`] (`nv.gauge`).
///
/// Linear gauges realize as native `<meter>` elements; circular gauges realize as an accessible
/// `<div role="meter">` hosting a crisp inline SVG ring.
#[derive(Debug, Default, Clone, Copy)]
pub struct GaugeWebSystem;

impl GaugeWebSystem {
    /// Returns sanitized `(min, max, clamped_value)` guaranteed finite with `max > min` and `-0.0`
    /// normalized to `+0.0`.
    fn sanitized_bounds(row: &GaugeRef<'_>) -> (f32, f32, f32) {
        let (min, max, val) = (row.min(), row.max(), row.value());
        if min.is_finite() && max.is_finite() && max > min {
            let clamped = if val.is_finite() {
                val.clamp(min, max)
            } else {
                min
            };
            (
                if min == 0.0 { 0.0 } else { min },
                if max == 0.0 { 0.0 } else { max },
                if clamped == 0.0 { 0.0 } else { clamped },
            )
        } else {
            (0.0, 1.0, 0.0)
        }
    }

    fn write_ring_svg(row: &GaugeRef<'_>, out: &mut String) {
        let frac = row.normalized_fraction();
        let dash_offset = RING_CIRCUMFERENCE * (1.0 - frac);
        let _ = write!(
            out,
            "<svg viewBox=\"0 0 36 36\" width=\"100%\" height=\"100%\" class=\"nv-gauge-ring\" aria-hidden=\"true\">"
        );
        let _ = write!(
            out,
            "<circle class=\"nv-gauge-track\" cx=\"18\" cy=\"18\" r=\"{RING_RADIUS}\" fill=\"none\" stroke=\"var(--nv-gauge-tint,currentColor)\" stroke-opacity=\"0.2\" stroke-width=\"3.5\"/>"
        );
        if frac > 0.0 {
            let _ = write!(
                out,
                "<circle class=\"nv-gauge-arc\" cx=\"18\" cy=\"18\" r=\"{RING_RADIUS}\" fill=\"none\" stroke=\"var(--nv-gauge-tint,currentColor)\" stroke-width=\"3.5\" stroke-linecap=\"round\" stroke-dasharray=\"{RING_CIRCUMFERENCE:.2}\" stroke-dashoffset=\"{dash_offset:.2}\" transform=\"rotate(-90 18 18)\"/>"
            );
        }
        let vt = row.value_text();
        if !vt.is_empty() {
            out.push_str(
                "<text class=\"nv-gauge-label\" x=\"18\" y=\"18\" text-anchor=\"middle\" dominant-baseline=\"central\" font-size=\"9\" fill=\"currentColor\">",
            );
            push_text_escaped(vt, out);
            out.push_str("</text>");
        }
        out.push_str("</svg>");
    }

    fn write_tint_css(tint: Option<Rgba>, out: &mut String) {
        let Some(c) = tint else {
            return;
        };
        out.push_str("--nv-gauge-tint:");
        ColorRgba::from(c).write_css(out);
        out.push(';');
    }
}

impl WebTableSystem for GaugeWebSystem {
    fn slot(&self) -> TableSlot {
        Gauge::slot()
    }

    fn priority(&self) -> u8 {
        115
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_INNER | WebTableCaps::STYLE
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Accessibility::slot().bit())
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        let row = store.try_row::<Gauge>(node)?;
        Some(if row.style().is_linear() {
            "meter"
        } else {
            "div"
        })
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<Gauge>(node) else {
            return;
        };
        let core = CoreGaugeAria::resolve(store, node);
        let (min, max, val) = Self::sanitized_bounds(&row);
        let mut num = [0u8; 24];
        write_attr("data-nv-gauge-style", row.style().as_str(), out);
        if row.style().is_linear() {
            write_attr("min", format_f64(&mut num, f64::from(min)), out);
            write_attr("max", format_f64(&mut num, f64::from(max)), out);
            write_attr("value", format_f64(&mut num, f64::from(val)), out);
        } else {
            if !core.role {
                write_attr("role", "meter", out);
            }
            if !core.value_min {
                write_attr("aria-valuemin", format_f64(&mut num, f64::from(min)), out);
            }
            if !core.value_max {
                write_attr("aria-valuemax", format_f64(&mut num, f64::from(max)), out);
            }
            if !core.value_now {
                write_attr("aria-valuenow", format_f64(&mut num, f64::from(val)), out);
            }
        }
        let label = row.label();
        if !core.label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        let value_text = row.value_text();
        if !core.value_text && !value_text.is_empty() {
            write_attr("aria-valuetext", value_text, out);
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
        let Some(row) = store.try_row::<Gauge>(node) else {
            return false;
        };
        if row.style().is_linear() {
            let vt = row.value_text();
            if !vt.is_empty() {
                push_text_escaped(vt, out);
                return true;
            }
            return false;
        }
        Self::write_ring_svg(&row, out);
        true
    }

    fn resolve_style(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
        let Some(row) = store.try_row::<Gauge>(node) else {
            return;
        };
        if row.style().is_linear() {
            out.push_base_class_rule(LINEAR_BASE_CLASS, LINEAR_BASE_CSS);
            for (key, css) in LINEAR_PSEUDO_RULES {
                out.push_at_rule(key, css);
            }
        } else {
            for (key, css) in RING_SVG_RULES {
                out.push_at_rule(key, css);
            }
        }
        let mut decls = String::new();
        Self::write_tint_css(row.tint(), &mut decls);
        if !decls.is_empty() {
            out.push_hashed_class_rule("nv-g-", decls);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Gauge>(node) else {
            return;
        };
        let core = CoreGaugeAria::resolve(store, node);
        let (min, max, val) = Self::sanitized_bounds(&row);
        let mut num = [0u8; 24];
        ctx.set_attr(node, "data-nv-gauge-style", row.style().as_str());

        if row.style().is_linear() {
            ctx.sync_fallback_attr(node, "role", core.role, None);
            ctx.sync_fallback_attr(node, "aria-valuemin", core.value_min, None);
            ctx.sync_fallback_attr(node, "aria-valuemax", core.value_max, None);
            ctx.sync_fallback_attr(node, "aria-valuenow", core.value_now, None);
            ctx.set_attr(node, "min", format_f64(&mut num, f64::from(min)));
            ctx.set_attr(node, "max", format_f64(&mut num, f64::from(max)));
            ctx.set_attr(node, "value", format_f64(&mut num, f64::from(val)));

            let vt = row.value_text();
            if vt.is_empty() {
                ctx.clear_inner_html(node);
            } else {
                let mut escaped = String::with_capacity(vt.len());
                push_text_escaped(vt, &mut escaped);
                ctx.set_inner_html(node, escaped);
            }
        } else {
            ctx.remove_attr(node, "min");
            ctx.remove_attr(node, "max");
            ctx.remove_attr(node, "value");
            ctx.sync_fallback_attr(node, "role", core.role, Some("meter"));
            ctx.sync_fallback_attr(
                node,
                "aria-valuemin",
                core.value_min,
                Some(format_f64(&mut num, f64::from(min))),
            );
            ctx.sync_fallback_attr(
                node,
                "aria-valuemax",
                core.value_max,
                Some(format_f64(&mut num, f64::from(max))),
            );
            ctx.sync_fallback_attr(
                node,
                "aria-valuenow",
                core.value_now,
                Some(format_f64(&mut num, f64::from(val))),
            );

            let mut svg = String::with_capacity(320);
            Self::write_ring_svg(&row, &mut svg);
            ctx.set_inner_html(node, svg);
        }

        let label = row.label();
        ctx.sync_fallback_attr(
            node,
            "aria-label",
            core.label,
            (!label.is_empty()).then_some(label),
        );
        let value_text = row.value_text();
        ctx.sync_fallback_attr(
            node,
            "aria-valuetext",
            core.value_text,
            (!value_text.is_empty()).then_some(value_text),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_gauge::GaugeStyle;
    use nativeview_store::ChangeSet;

    #[test]
    fn linear_gauge_renders_meter_and_circular_renders_accessible_svg_ring() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let lin = tx.create();
        let circ = tx.create();
        tx.edit::<Gauge>(lin)
            .value(75.0)
            .min(0.0)
            .max(100.0)
            .style(GaugeStyle::Linear)
            .label("Battery")
            .value_text("75%")
            .tint(Some(Rgba::rgb(0, 122, 255)));
        tx.edit::<Gauge>(circ)
            .value(0.5)
            .min(0.0)
            .max(1.0)
            .style(GaugeStyle::Circular)
            .label("CPU <Load>")
            .value_text("50%");
        tx.set_children(NodeId::ROOT, &[lin, circ]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(GaugeWebSystem);
        let html = web.render_html(&store);
        assert!(html.contains("<meter"), "linear gauge uses <meter>: {html}");
        assert!(html.contains("min=\"0\""), "{html}");
        assert!(html.contains("max=\"100\""), "{html}");
        assert!(html.contains("value=\"75\""), "{html}");
        assert!(html.contains("aria-label=\"Battery\""), "{html}");
        assert!(html.contains("role=\"meter\""), "circular gauge uses role=meter: {html}");
        assert!(html.contains("aria-valuenow=\"0.5\""), "{html}");
        assert!(html.contains("aria-label=\"CPU &lt;Load&gt;\""), "escapes label: {html}");
        assert!(html.contains("<svg viewBox=\"0 0 36 36\""), "emits inline SVG ring: {html}");

        // Live commit path syncs attributes and clears stale ones on style switch.
        web.commit(&store, &changes).expect("commit");
        assert!(web.renderer().plugin_inner_html(circ).is_some_and(|s| s.contains("<circle")));

        let mut tx2 = store.tx();
        tx2.edit::<Gauge>(circ).style(GaugeStyle::LinearCapacity).value(0.8);
        let mut changes2 = ChangeSet::default();
        tx2.commit_into(&mut changes2);
        web.commit(&store, &changes2).expect("commit style switch");
        let attrs = web.renderer().plugin_attrs(circ);
        assert!(attrs.iter().any(|(k, v)| k == "value" && v == "0.8"));
        assert!(!attrs.iter().any(|(k, _)| k == "role"));
    }

    #[test]
    fn gauge_web_normalizes_neg_zero_and_defers_to_coattached_accessibility() {
        use nativeview_tables::tables::AriaRole;

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let g = tx.create();
        tx.edit::<Accessibility>(g)
            .role(Some(AriaRole::Status))
            .label("Core Battery")
            .value_text("Core 0%")
            .value_min(Some(0.0))
            .value_max(Some(100.0))
            .value_now(Some(0.0));
        tx.edit::<Gauge>(g)
            .value(-0.0)
            .min(-0.0)
            .max(100.0)
            .style(GaugeStyle::Circular)
            .label("Plugin Battery")
            .value_text("Plugin 0%");
        tx.set_children(NodeId::ROOT, &[g]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(GaugeWebSystem);
        let html = web.render_html(&store);
        assert!(!html.contains("\"-0\""), "must never emit -0: {html}");
        assert_eq!(html.matches("role=").count(), 1, "zero duplicate role: {html}");
        assert_eq!(html.matches("aria-label=").count(), 1, "zero duplicate aria-label: {html}");
        assert_eq!(html.matches("aria-valuetext=").count(), 1, "zero duplicate aria-valuetext: {html}");
        assert_eq!(html.matches("aria-valuemin=").count(), 1, "zero duplicate aria-valuemin: {html}");
        assert_eq!(html.matches("aria-valuemax=").count(), 1, "zero duplicate aria-valuemax: {html}");
        assert_eq!(html.matches("aria-valuenow=").count(), 1, "zero duplicate aria-valuenow: {html}");
        assert!(html.contains("role=\"status\""), "core role wins: {html}");
        assert!(html.contains("aria-label=\"Core Battery\""), "core label wins: {html}");

        // Live commit: core owns ARIA initially, so plugin_attrs omits overridden attrs.
        web.commit(&store, &changes).expect("commit");
        let attrs = web.renderer().plugin_attrs(g);
        assert!(!attrs.iter().any(|(k, _)| k == "role" || k == "aria-label" || k == "aria-valuenow"));

        // Detaching core `Accessibility` re-runs GaugeWebSystem via `watches_slot` and restores plugin ARIA.
        let mut tx2 = store.tx();
        tx2.detach::<Accessibility>(g);
        let mut changes2 = ChangeSet::default();
        tx2.commit_into(&mut changes2);
        web.commit(&store, &changes2).expect("detach a11y");
        let attrs2 = web.renderer().plugin_attrs(g);
        assert!(attrs2.iter().any(|(k, v)| k == "role" && v == "meter"));
        assert!(attrs2.iter().any(|(k, v)| k == "aria-label" && v == "Plugin Battery"));
        assert!(attrs2.iter().any(|(k, v)| k == "aria-valuenow" && v == "0"));

        // Re-attaching core `Accessibility` cleanly releases plugin ownership via `forget_attr`.
        let mut tx3 = store.tx();
        tx3.edit::<Accessibility>(g).role(Some(AriaRole::Status));
        let mut changes3 = ChangeSet::default();
        tx3.commit_into(&mut changes3);
        web.commit(&store, &changes3).expect("reattach a11y");
        let attrs3 = web.renderer().plugin_attrs(g);
        assert!(!attrs3.iter().any(|(k, _)| k == "role"), "plugin must relinquish role to core");
        assert!(attrs3.iter().any(|(k, v)| k == "aria-label" && v == "Plugin Battery"));
    }

    #[test]
    fn gauge_web_ring_uses_css_var_and_diffs_across_polarities() {
        use nativeview_backend_web::ssr_variants::ssr_style_overrides;
        use nativeview_backend_web::WebTableRegistry;

        let make = |tint: Option<Rgba>| {
            let mut s = NodeStore::new();
            let mut tx = s.tx();
            let circ = tx.create();
            let lin = tx.create();
            tx.set_children(NodeId::ROOT, &[circ, lin]);
            tx.edit::<Gauge>(circ)
                .value(0.6)
                .style(GaugeStyle::Circular)
                .tint(tint);
            tx.edit::<Gauge>(lin)
                .value(0.6)
                .style(GaugeStyle::Linear)
                .tint(tint);
            tx.commit_into(&mut ChangeSet::default());
            s
        };
        let dark = make(Some(Rgba::rgb(56, 189, 248)));
        let light = make(Some(Rgba::rgb(2, 132, 199)));

        let mut web = WebBackend::new();
        web.register_table_system(GaugeWebSystem);
        let ssr = web.render_ssr(&dark);
        assert!(
            ssr.html.contains("stroke=\"var(--nv-gauge-tint,currentColor)\""),
            "circular ring must read --nv-gauge-tint: {}",
            ssr.html
        );
        assert!(!ssr.html.contains("stroke=\"rgba("), "must not bake literal rgba into SVG: {}", ssr.html);
        assert!(!ssr.html.contains(" style=\""), "strict-CSP output must emit zero inline style attributes: {}", ssr.html);
        assert!(ssr.style_css.contains("--nv-gauge-tint:#38bdf8;"), "{}", ssr.style_css);
        assert!(ssr.style_css.contains("svg.nv-gauge-ring{display:block;}"), "{}", ssr.style_css);
        assert!(
            ssr.style_css.contains("meter.nv-gauge-lin::-webkit-meter-inner-element{border-radius:inherit;}"),
            "{}",
            ssr.style_css
        );
        assert!(
            ssr.style_css.contains("meter.nv-gauge-lin::-webkit-meter-optimum-value{height:100%;background:var(--nv-gauge-tint,currentColor);border-radius:inherit;}"),
            "{}",
            ssr.style_css
        );
        assert!(
            ssr.style_css.contains("@media (forced-colors:active){meter.nv-gauge-lin{border:1px solid CanvasText;background:Canvas;forced-color-adjust:none;}}"),
            "{}",
            ssr.style_css
        );
        assert!(
            ssr.html.contains("class=\"nv-gauge-track\"") && ssr.html.contains("class=\"nv-gauge-arc\""),
            "circular ring must classify track & arc for forced-colors shape/ink contrast: {}",
            ssr.html
        );
        assert!(
            ssr.style_css.contains("@media (forced-colors:active){svg.nv-gauge-ring{forced-color-adjust:none;color:CanvasText;}}"),
            "circular ring must opt into forced-colors system ink: {}",
            ssr.style_css
        );
        assert!(
            ssr.style_css.contains("@media (forced-colors:active){svg.nv-gauge-ring .nv-gauge-track{stroke:CanvasText;stroke-opacity:1;stroke-width:1.5;}}"),
            "circular ring track must use distinct thin CanvasText ring: {}",
            ssr.style_css
        );
        assert!(
            ssr.style_css.contains("@media (forced-colors:active){svg.nv-gauge-ring .nv-gauge-arc{stroke:Highlight;stroke-width:4;}}"),
            "circular ring value arc must use bold Highlight stroke: {}",
            ssr.style_css
        );
        assert!(
            ssr.style_css.contains("@media (forced-colors:active){svg.nv-gauge-ring .nv-gauge-label{fill:CanvasText;}}"),
            "circular ring center label must use CanvasText ink: {}",
            ssr.style_css
        );

        let mut reg = WebTableRegistry::new();
        reg.register(GaugeWebSystem);
        let overrides = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
        assert_eq!(overrides.len(), 2, "{overrides:?}");
        let expected_prefix = match nativeview_backend_web::CssClassNaming::default() {
            nativeview_backend_web::CssClassNaming::Readable => ".nv-g-",
            nativeview_backend_web::CssClassNaming::Compact => "._p",
        };
        assert!(
            overrides.iter().any(|r| r.selector.starts_with(expected_prefix) && r.declarations == "--nv-gauge-tint:#0284c7;"),
            "{overrides:?}"
        );
        assert!(
            overrides.iter().any(|r| r.selector.contains(LINEAR_BASE_CLASS) && r.declarations == "--nv-gauge-tint:#0284c7;"),
            "{overrides:?}"
        );
    }

    #[test]
    fn linear_gauge_polarity_override_preserves_track_background_color() {
        use nativeview_backend_web::ssr_variants::ssr_style_overrides;
        use nativeview_backend_web::WebTableRegistry;
        use nativeview_tables::tables::Visual;

        let make = |bg: Option<Rgba>| {
            let mut s = NodeStore::new();
            let mut tx = s.tx();
            let lin = tx.create();
            tx.set_children(NodeId::ROOT, &[lin]);
            if let Some(c) = bg {
                tx.edit::<Visual>(lin).background(c);
            }
            tx.edit::<Gauge>(lin)
                .value(0.5)
                .style(GaugeStyle::Linear)
                .tint(Some(Rgba::rgb(16, 185, 129)));
            tx.commit_into(&mut ChangeSet::default());
            s
        };
        let base = make(Some(Rgba::rgb(15, 23, 42)));
        let variant = make(None);
        let mut reg = WebTableRegistry::new();
        reg.register(GaugeWebSystem);
        let overrides = ssr_style_overrides(&base, &variant, &reg).expect("same tree");
        assert!(
            overrides.iter().any(|r| r.declarations.contains("background:color-mix(")),
            "clearing Visual::background in variant must restore base track background, not unset: {overrides:?}"
        );
        assert!(
            overrides.iter().all(|r| !r.declarations.contains("background:unset;") && !r.declarations.contains("background-color:unset;")),
            "must never emit unlayered background:unset that wipes the linear track: {overrides:?}"
        );
    }
}
