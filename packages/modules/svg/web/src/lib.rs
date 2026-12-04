//! Web DOM & SSR adapter for `nativeview-svg` (`WebTableSystem`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot};
use nativeview_svg::{ColorRgba, Svg, SvgPicture};

/// `WebTableSystem` plugin for [`Svg`] (`nv.svg`).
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

    fn write_tint_decl(tint: Option<Rgba>, out: &mut String) {
        let Some(c) = tint else {
            return;
        };
        out.push_str("--nv-svg-tint:");
        ColorRgba::from(c).write_css(out);
        out.push(';');
    }
}

impl WebTableSystem for SvgWebSystem {
    fn slot(&self) -> TableSlot {
        Svg::slot()
    }

    fn priority(&self) -> u8 {
        120
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::STYLE | WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_INNER
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("svg")
    }

    fn namespace(&self) -> Option<&'static str> {
        Some("http://www.w3.org/2000/svg")
    }

    fn resolve_style(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
        let Some(row) = store.try_row::<Svg>(node) else {
            return;
        };
        let mut decls = String::new();
        Self::write_tint_decl(row.tint(), &mut decls);
        if !decls.is_empty() {
            out.push_hashed_class_rule("nv-svg-", decls);
        }
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        if let Some((vb, mirror)) = Self::write_view_box_and_mirror(store, node) {
            out.push_str(" viewBox=\"");
            out.push_str(&vb);
            out.push('"');
            if mirror {
                out.push_str(" data-nv-mirror=\"directional\"");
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
                ctx.set_attr(node, "data-nv-mirror", "directional");
            } else {
                ctx.remove_attr(node, "data-nv-mirror");
            }
            let mut inner = String::new();
            if Self::write_inner_into(store, node, &mut inner) {
                ctx.set_inner_html(node, inner);
            }
        } else {
            ctx.remove_attr(node, "viewBox");
            ctx.remove_attr(node, "data-nv-mirror");
            ctx.clear_inner_html(node);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::ssr_variants::ssr_style_overrides;
    use nativeview_backend_web::{WebBackend, WebTableRegistry};
    use nativeview_store::ChangeSet;
    use nativeview_svg::{Paint, VectorPathCmd, VectorShape};
    use nativeview_tables::tables::Typography;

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
    fn svg_web_uses_tint_css_var_and_diffs_across_polarities_without_typography_collision() {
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

        // Inner `<path>` markup reads `--nv-svg-tint` (default `#000`) + `fill-opacity`, keeping fixed colors literal.
        assert!(dark_ssr.html.contains("fill=\"var(--nv-svg-tint,#000)\""), "{}", dark_ssr.html);
        assert!(dark_ssr.html.contains("fill-opacity=\"0.502\""), "{}", dark_ssr.html);
        assert!(dark_ssr.html.contains("stroke=\"var(--nv-svg-tint,#000)\""), "{}", dark_ssr.html);
        assert!(dark_ssr.html.contains("fill=\"#ef4444\""), "{}", dark_ssr.html);

        // Class CSS drives `--nv-svg-tint` only when tinted; untinted omits the rule and falls back to `#000`.
        assert!(dark_ssr.style_css.contains("--nv-svg-tint:#f8fafc;"), "{}", dark_ssr.style_css);
        assert!(light_ssr.style_css.contains("--nv-svg-tint:#0f172a;"), "{}", light_ssr.style_css);
        assert!(!untinted_ssr.style_css.contains("--nv-svg-tint:"), "{}", untinted_ssr.style_css);

        // 4-polarity SSR diffing recolors via class rule override without changing HTML.
        let mut reg = WebTableRegistry::new();
        reg.register(SvgWebSystem);
        let overrides = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
        assert_eq!(overrides.len(), 1, "{overrides:?}");
        let expected_prefix = match nativeview_backend_web::CssClassNaming::default() {
            nativeview_backend_web::CssClassNaming::Readable => ".nv-svg-",
            nativeview_backend_web::CssClassNaming::Compact => "._p",
        };
        assert!(overrides[0].selector.starts_with(expected_prefix), "{overrides:?}");
        assert_eq!(overrides[0].declarations, "--nv-svg-tint:#0f172a;");

        let to_untinted = ssr_style_overrides(&dark, &untinted, &reg).expect("same tree");
        assert_eq!(to_untinted.len(), 1, "{to_untinted:?}");
        assert_eq!(to_untinted[0].declarations, "--nv-svg-tint:unset;");

        // Co-attached Typography::color never collides with `--nv-svg-tint`.
        let mut typo_svg = NodeStore::new();
        let mut tx = typo_svg.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Typography>(n).color(Rgba::rgb(255, 0, 0));
        tx.edit::<Svg>(n)
            .picture(Some(pic))
            .tint(Some(Rgba::rgb(15, 23, 42)));
        tx.commit_into(&mut ChangeSet::default());
        let co_ssr = web.render_ssr(&typo_svg);
        assert!(co_ssr.style_css.contains("color:#ff0000;"), "{}", co_ssr.style_css);
        assert!(co_ssr.style_css.contains("--nv-svg-tint:#0f172a;"), "{}", co_ssr.style_css);
    }
}
