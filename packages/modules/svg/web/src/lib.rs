//! Web DOM & SSR adapter for `nve-svg` (`WebTableSystem`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt::Write as _;

use nve_backend_web::css::format_content_class;
use nve_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableSystem};
use nve_store::{NodeId, NodeStore, NveTable, Rgba, TableSlot};
use nve_svg::{Svg, SvgPicture};

/// `WebTableSystem` plugin for [`Svg`] (`nve.svg`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SvgWebSystem;

impl SvgWebSystem {
    fn write_view_box_and_mirror(store: &NodeStore, node: NodeId) -> Option<(String, bool)> {
        let row = store.try_row::<Svg>(node)?;
        let pic = store.resource::<SvgPicture>(row.picture())?;
        let mut vb = String::with_capacity(24);
        pic.write_view_box_into(&mut vb);
        Some((vb, row.mirror_directional()))
    }

    fn write_inner_into(store: &NodeStore, node: NodeId, out: &mut String) -> bool {
        let Some(row) = store.try_row::<Svg>(node) else {
            return false;
        };
        let Some(pic) = store.resource::<SvgPicture>(row.picture()) else {
            return false;
        };
        pic.write_svg_children_current_color_into(out);
        true
    }

    fn write_color_decl(tint: Option<Rgba>, out: &mut String) {
        out.push_str("color:");
        match tint {
            Some(c) if c.a() == 255 => {
                let _ = write!(out, "#{:02x}{:02x}{:02x};", c.r(), c.g(), c.b());
            }
            Some(c) => {
                let _ = write!(
                    out,
                    "rgba({},{},{},{});",
                    c.r(),
                    c.g(),
                    c.b(),
                    f32::from(c.a()) / 255.0
                );
            }
            None => out.push_str("#000;"),
        }
    }
}

impl WebTableSystem for SvgWebSystem {
    fn slot(&self) -> TableSlot {
        Svg::slot()
    }

    fn priority(&self) -> u8 {
        120
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("svg")
    }

    fn namespace(&self) -> Option<&'static str> {
        Some("http://www.w3.org/2000/svg")
    }

    fn resolve_style(&self, store: &NodeStore, node: NodeId, out: &mut ResolvedNodeStyle) {
        let Some(row) = store.try_row::<Svg>(node) else {
            return;
        };
        let mut decls = String::with_capacity(32);
        Self::write_color_decl(row.tint(), &mut decls);
        let cls = format_content_class("nve-svg-", &[decls.as_bytes()]);
        out.push_class_rule(cls, decls);
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if let Some((vb, mirror)) = Self::write_view_box_and_mirror(store, node) {
            out.push_str(" viewBox=\"");
            out.push_str(&vb);
            out.push('"');
            if mirror {
                out.push_str(" data-nve-mirror=\"directional\"");
            }
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
        Self::write_inner_into(store, node, out)
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        if let Some((vb, mirror)) = Self::write_view_box_and_mirror(store, node) {
            ctx.set_attr(node, "viewBox", &vb);
            if mirror {
                ctx.set_attr(node, "data-nve-mirror", "directional");
            } else {
                ctx.remove_attr(node, "data-nve-mirror");
            }
            let mut inner = String::new();
            if Self::write_inner_into(store, node, &mut inner) {
                ctx.set_inner_html(node, inner);
            }
        } else {
            ctx.remove_attr(node, "viewBox");
            ctx.remove_attr(node, "data-nve-mirror");
            ctx.clear_inner_html(node);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_web::ssr_variants::ssr_style_overrides;
    use nve_backend_web::{WebBackend, WebTableRegistry};
    use nve_store::ChangeSet;
    use nve_svg::{ColorRgba, Paint, VectorPathCmd, VectorShape};

    fn svg_store(pic: &SvgPicture, tint: Option<Rgba>) -> NodeStore {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Svg>(n).picture(Some(pic.clone())).tint(tint);
        tx.commit_into(&mut ChangeSet::default());
        store
    }

    #[test]
    fn svg_web_uses_current_color_and_diffs_across_polarities() {
        let pic = SvgPicture::new(
            (0.0, 0.0, 24.0, 24.0),
            vec![
                VectorShape::filled(
                    vec![VectorPathCmd::MoveTo(0.0, 0.0), VectorPathCmd::LineTo(10.0, 10.0), VectorPathCmd::Close],
                    Paint::CurrentColor { alpha: 128 },
                )
                .with_stroke(Paint::CURRENT_COLOR, 2.0),
                VectorShape::filled(
                    vec![VectorPathCmd::MoveTo(2.0, 2.0), VectorPathCmd::LineTo(8.0, 8.0), VectorPathCmd::Close],
                    ColorRgba::rgb(0xef, 0x44, 0x44),
                ),
            ],
        );

        let dark = svg_store(&pic, Some(Rgba::rgb(248, 250, 252)));
        let light = svg_store(&pic, Some(Rgba::rgb(15, 23, 42)));
        let untinted = svg_store(&pic, None);

        let mut web = WebBackend::new();
        web.register_table_system(SvgWebSystem);

        let dark_ssr = web.render_ssr(&dark);
        let light_ssr = web.render_ssr(&light);
        let untinted_ssr = web.render_ssr(&untinted);

        // Inner `<path>` markup uses `currentColor` + `fill-opacity`, keeping fixed colors literal.
        assert!(dark_ssr.html.contains("fill=\"currentColor\""), "{}", dark_ssr.html);
        assert!(dark_ssr.html.contains("fill-opacity=\"0.502\""), "{}", dark_ssr.html);
        assert!(dark_ssr.html.contains("stroke=\"currentColor\""), "{}", dark_ssr.html);
        assert!(dark_ssr.html.contains("fill=\"#ef4444\""), "{}", dark_ssr.html);

        // Class CSS drives `color`, including explicit `#000` for untinted (`Paint::CurrentColor::resolve(None) == BLACK`).
        assert!(dark_ssr.style_css.contains("color:#f8fafc;"), "{}", dark_ssr.style_css);
        assert!(light_ssr.style_css.contains("color:#0f172a;"), "{}", light_ssr.style_css);
        assert!(untinted_ssr.style_css.contains("color:#000;"), "{}", untinted_ssr.style_css);

        // 4-polarity SSR diffing recolors via class rule override without changing HTML.
        let mut reg = WebTableRegistry::new();
        reg.register(SvgWebSystem);
        let overrides = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
        assert_eq!(overrides.len(), 1, "{overrides:?}");
        assert!(overrides[0].selector.starts_with(".nve-svg-"), "{overrides:?}");
        assert_eq!(overrides[0].declarations, "color:#0f172a;");

        let to_untinted = ssr_style_overrides(&dark, &untinted, &reg).expect("same tree");
        assert_eq!(to_untinted.len(), 1, "{to_untinted:?}");
        assert_eq!(to_untinted[0].declarations, "color:#000;");
    }
}
