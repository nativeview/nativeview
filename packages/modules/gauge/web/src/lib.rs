//! Web DOM & SSR adapter for `nve-gauge` (`WebTableSystem`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt::Write as _;

use nve_backend_web::html::{push_text_escaped, write_attr};
use nve_backend_web::{WebSystemCommitCtx, WebTableSystem};
use nve_gauge::{Gauge, GaugeRef};
use nve_store::{NodeId, NodeStore, NveTable, Rgba, TableSlot};

/// Radius of the circular ring inside the `0 0 36 36` SVG viewBox.
const RING_RADIUS: f32 = 15.0;
/// Circumference `2 * pi * 15.0`.
const RING_CIRCUMFERENCE: f32 = 2.0 * core::f32::consts::PI * RING_RADIUS;

/// `WebTableSystem` plugin for [`Gauge`] (`nve.gauge`).
///
/// Linear gauges realize as native `<meter>` elements; circular gauges realize as an accessible
/// `<div role="meter">` hosting a crisp inline SVG ring.
#[derive(Debug, Default, Clone, Copy)]
pub struct GaugeWebSystem;

impl GaugeWebSystem {
    /// Returns sanitized `(min, max, clamped_value)` guaranteed finite with `max > min`.
    fn sanitized_bounds(row: &GaugeRef<'_>) -> (f32, f32, f32) {
        let (min, max, val) = (row.min(), row.max(), row.value());
        if min.is_finite() && max.is_finite() && max > min {
            let clamped = if val.is_finite() {
                val.clamp(min, max)
            } else {
                min
            };
            (min, max, clamped)
        } else {
            (0.0, 1.0, 0.0)
        }
    }

    fn write_ring_svg(row: &GaugeRef<'_>, out: &mut String) {
        let frac = row.normalized_fraction();
        let dash_offset = RING_CIRCUMFERENCE * (1.0 - frac);
        let stroke = match row.tint() {
            Some(c) => {
                let mut s = String::with_capacity(28);
                let _ = write!(
                    s,
                    "rgba({},{},{},{:.3})",
                    c.r(),
                    c.g(),
                    c.b(),
                    f32::from(c.a()) / 255.0
                );
                s
            }
            None => String::from("currentColor"),
        };
        let _ = write!(
            out,
            "<svg viewBox=\"0 0 36 36\" width=\"100%\" height=\"100%\" aria-hidden=\"true\" style=\"display:block\">"
        );
        let _ = write!(
            out,
            "<circle cx=\"18\" cy=\"18\" r=\"{RING_RADIUS}\" fill=\"none\" stroke=\"{stroke}\" stroke-opacity=\"0.2\" stroke-width=\"3.5\"/>"
        );
        if frac > 0.0 {
            let _ = write!(
                out,
                "<circle cx=\"18\" cy=\"18\" r=\"{RING_RADIUS}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"3.5\" stroke-linecap=\"round\" stroke-dasharray=\"{RING_CIRCUMFERENCE:.2}\" stroke-dashoffset=\"{dash_offset:.2}\" transform=\"rotate(-90 18 18)\"/>"
            );
        }
        let vt = row.value_text();
        if !vt.is_empty() {
            out.push_str(
                "<text x=\"18\" y=\"18\" text-anchor=\"middle\" dominant-baseline=\"central\" font-size=\"9\" fill=\"currentColor\">",
            );
            push_text_escaped(vt, out);
            out.push_str("</text>");
        }
        out.push_str("</svg>");
    }

    fn write_tint_css(tint: Option<Rgba>, is_linear: bool, out: &mut String) {
        let Some(c) = tint else {
            return;
        };
        let a = f32::from(c.a()) / 255.0;
        if is_linear {
            let _ = write!(out, "accent-color:rgba({},{},{},{a:.3});", c.r(), c.g(), c.b());
        } else {
            let _ = write!(out, "--nve-gauge-tint:rgba({},{},{},{a:.3});", c.r(), c.g(), c.b());
        }
    }
}

impl WebTableSystem for GaugeWebSystem {
    fn slot(&self) -> TableSlot {
        Gauge::slot()
    }

    fn priority(&self) -> u8 {
        115
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        let row = store.try_row::<Gauge>(node)?;
        Some(if row.style().is_linear() {
            "meter"
        } else {
            "div"
        })
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<Gauge>(node) else {
            return;
        };
        let (min, max, val) = Self::sanitized_bounds(&row);
        let mut num = String::with_capacity(16);
        write_attr("data-nve-gauge-style", row.style().as_str(), out);
        if row.style().is_linear() {
            let _ = write!(num, "{min}");
            write_attr("min", &num, out);
            num.clear();
            let _ = write!(num, "{max}");
            write_attr("max", &num, out);
            num.clear();
            let _ = write!(num, "{val}");
            write_attr("value", &num, out);
        } else {
            write_attr("role", "meter", out);
            let _ = write!(num, "{min}");
            write_attr("aria-valuemin", &num, out);
            num.clear();
            let _ = write!(num, "{max}");
            write_attr("aria-valuemax", &num, out);
            num.clear();
            let _ = write!(num, "{val}");
            write_attr("aria-valuenow", &num, out);
        }
        let label = row.label();
        if !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        let value_text = row.value_text();
        if !value_text.is_empty() {
            write_attr("aria-valuetext", value_text, out);
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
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

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<Gauge>(node) else {
            return;
        };
        Self::write_tint_css(row.tint(), row.style().is_linear(), out);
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
        let (min, max, val) = Self::sanitized_bounds(&row);
        let mut buf = String::with_capacity(16);
        ctx.set_attr(node, "data-nve-gauge-style", row.style().as_str());

        if row.style().is_linear() {
            ctx.remove_attr(node, "role");
            ctx.remove_attr(node, "aria-valuemin");
            ctx.remove_attr(node, "aria-valuemax");
            ctx.remove_attr(node, "aria-valuenow");
            let _ = write!(buf, "{min}");
            ctx.set_attr(node, "min", &buf);
            buf.clear();
            let _ = write!(buf, "{max}");
            ctx.set_attr(node, "max", &buf);
            buf.clear();
            let _ = write!(buf, "{val}");
            ctx.set_attr(node, "value", &buf);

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
            ctx.set_attr(node, "role", "meter");
            let _ = write!(buf, "{min}");
            ctx.set_attr(node, "aria-valuemin", &buf);
            buf.clear();
            let _ = write!(buf, "{max}");
            ctx.set_attr(node, "aria-valuemax", &buf);
            buf.clear();
            let _ = write!(buf, "{val}");
            ctx.set_attr(node, "aria-valuenow", &buf);

            let mut svg = String::with_capacity(320);
            Self::write_ring_svg(&row, &mut svg);
            ctx.set_inner_html(node, svg);
        }

        let label = row.label();
        if !label.is_empty() {
            ctx.set_attr(node, "aria-label", label);
        } else {
            ctx.remove_attr(node, "aria-label");
        }
        let value_text = row.value_text();
        if !value_text.is_empty() {
            ctx.set_attr(node, "aria-valuetext", value_text);
        } else {
            ctx.remove_attr(node, "aria-valuetext");
        }

        let mut css = String::new();
        Self::write_tint_css(row.tint(), row.style().is_linear(), &mut css);
        ctx.set_inline_css(node, css);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_web::WebBackend;
    use nve_engine::StoreBackend;
    use nve_gauge::GaugeStyle;
    use nve_store::ChangeSet;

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
}
