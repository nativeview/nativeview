//! Web DOM & SSR adapter for `nativeview-svg` (`WebTableSystem`).
//!
//! [`SvgWebSystem`] renders `nv.svg` nodes as inline `<svg>` elements in SSR and the live `wasm32`
//! DOM. The markup is generated from the node's validated `SvgPicture` vector data rather than copied
//! from the source file, `<defs>` IDs include the surface scope and node to distinguish `url(#...)`,
//! `tint` maps to `currentColor` through `--nv-svg-tint`, and directional icons carry
//! `data-nv-mirror="directional"` so they flip in right-to-left layouts.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! web.table_registry_mut().register(nativeview_svg_web::SvgWebSystem);
//! ```

use std::sync::{Arc, Mutex, OnceLock};

use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::document_host::scope::scope_dom_id;
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot};
use nativeview_svg::{ColorRgba, Svg, SvgPicture, SvgPictureView};

const PICTURE_WORD_MASK: u32 = 1u32 << Svg::PICTURE.word();
const MIRROR_WORD_MASK: u32 = 1u32 << Svg::MIRROR_DIRECTIONAL.word();

const _: () = {
    assert!(Svg::TINT.word() != Svg::PICTURE.word());
};

const WEB_SVG_CACHE_MAX_ENTRIES: usize = 512;
const WEB_SVG_CACHE_MAX_BYTES: usize = 256 * 1024;

/// Forced-colors system palette mapping for `nv.svg` meter/slider scales (`CanvasText`), active
/// fills/markers (`Highlight`), rotary-dial thumbs (`Highlight` border on `Canvas`), and disabled
/// controls (`GrayText`). Emitted once per document whenever an `nv.svg` node renders.
const FORCED_COLORS_SVG_RULE: (&str, &str) = (
    "nv-svg-fc",
    "@media (forced-colors:active){\
:where(svg.nv[data-slot$=\"-track\"]) :is(path,circle,rect,line,polyline,polygon)[stroke]:not([stroke=\"none\"]){stroke:CanvasText!important;stroke-opacity:1!important}\
:where(svg.nv[data-slot$=\"-track\"]) :is(path,circle,rect,line,polyline,polygon)[fill]:not([fill=\"none\"]){fill:CanvasText!important;fill-opacity:1!important}\
:where(svg.nv:is([data-slot=\"dial-value\"],[data-slot$=\"-fill\"]),[data-slot=\"dial-marker\"] svg.nv) :is(path,circle,rect,line,polyline,polygon)[stroke]:not([stroke=\"none\"]){stroke:Highlight!important;stroke-opacity:1!important}\
:where(svg.nv:is([data-slot=\"dial-value\"],[data-slot$=\"-fill\"]),[data-slot=\"dial-marker\"] svg.nv) :is(path,circle,rect,line,polyline,polygon)[fill]:not([fill=\"none\"]){fill:Highlight!important;fill-opacity:1!important}\
:where([data-slot=\"rotary-dial-thumb\"]){border-color:Highlight!important;background:Canvas!important}\
:where([aria-disabled=\"true\"]) :is(svg.nv[data-slot$=\"-track\"],svg.nv:is([data-slot=\"dial-value\"],[data-slot$=\"-fill\"]),[data-slot=\"dial-marker\"] svg.nv) :is(path,circle,rect,line,polyline,polygon)[stroke]:not([stroke=\"none\"]){stroke:GrayText!important;stroke-opacity:1!important}\
:where([aria-disabled=\"true\"]) :is(svg.nv[data-slot$=\"-track\"],svg.nv:is([data-slot=\"dial-value\"],[data-slot$=\"-fill\"]),[data-slot=\"dial-marker\"] svg.nv) :is(path,circle,rect,line,polyline,polygon)[fill]:not([fill=\"none\"]){fill:GrayText!important;fill-opacity:1!important}\
:where([aria-disabled=\"true\"] [data-slot=\"rotary-dial-thumb\"]){border-color:GrayText!important}\
}",
);

#[derive(Clone)]
struct CachedSvgHtml {
    words: Arc<[u32]>,
    view_box: Arc<str>,
    inner: Arc<str>,
}

fn web_svg_cache() -> &'static Mutex<SlabLru<u64, CachedSvgHtml, FastBuildHasher>> {
    static CACHE: OnceLock<Mutex<SlabLru<u64, CachedSvgHtml, FastBuildHasher>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(SlabLru::with_initial_capacity_and_hasher(
            WEB_SVG_CACHE_MAX_ENTRIES,
            WEB_SVG_CACHE_MAX_BYTES,
            32,
            FastBuildHasher,
        ))
    })
}

fn cached_svg_html(pic: SvgPictureView<'_>) -> (Arc<str>, Arc<str>) {
    let hash = pic.content_hash();
    let words = pic.words();
    {
        let mut cache = web_svg_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = cache.get_mut(&hash).filter(|e| *e.words == *words) {
            return (Arc::clone(&hit.view_box), Arc::clone(&hit.inner));
        }
    }
    let mut vb = String::with_capacity(24);
    pic.write_view_box_into(&mut vb);
    let mut inner = String::with_capacity(128);
    pic.write_svg_children_current_color_into(&mut inner);
    let view_box: Arc<str> = Arc::from(vb);
    let inner: Arc<str> = Arc::from(inner);
    let bytes = words.len() * 4 + view_box.len() + inner.len();
    let mut cache = web_svg_cache().lock().unwrap_or_else(|e| e.into_inner());
    cache.insert(
        hash,
        CachedSvgHtml {
            words: Arc::from(words),
            view_box: Arc::clone(&view_box),
            inner: Arc::clone(&inner),
        },
        bytes,
    );
    (view_box, inner)
}

/// `WebTableSystem` plugin for [`Svg`] (`nv.svg`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SvgWebSystem;

impl SvgWebSystem {
    fn write_view_box_and_mirror(store: &NodeStore, node: NodeId) -> Option<(Arc<str>, bool)> {
        let row = store.try_row::<Svg>(node)?;
        let pic = store.resource::<SvgPicture>(row.picture())?;
        let (vb, _) = cached_svg_html(pic);
        Some((vb, row.mirror_directional()))
    }

    fn node_defs_prefix(node: NodeId) -> String {
        format!("nv-n{:x}g{:x}", node.index(), node.generation())
    }

    fn write_defs(pic: SvgPictureView<'_>, node: NodeId, id_scope: Option<&str>, out: &mut String) {
        let prefix = Self::node_defs_prefix(node);
        pic.write_svg_children_current_color_with_prefix_into(&scope_dom_id(id_scope, &prefix), out);
    }

    fn write_inner_into(store: &NodeStore, node: NodeId, id_scope: Option<&str>, out: &mut String) -> bool {
        let Some(row) = store.try_row::<Svg>(node) else {
            return false;
        };
        let Some(pic) = store.resource::<SvgPicture>(row.picture()) else {
            return false;
        };
        if pic.has_defs() {
            Self::write_defs(pic, node, id_scope, out);
        } else {
            let (_, inner) = cached_svg_html(pic);
            out.push_str(&inner);
        }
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
        WebTableCaps::TAG | WebTableCaps::STYLE | WebTableCaps::STYLE_BY_ROW | WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_INNER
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
        out.push_at_rule(FORCED_COLORS_SVG_RULE.0, FORCED_COLORS_SVG_RULE.1);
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

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, id_scope: Option<&str>, out: &mut String) -> bool {
        Self::write_inner_into(store, node, id_scope, out)
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let picture_dirty = (dirty_words & PICTURE_WORD_MASK) != 0;
        let mirror_dirty = (dirty_words & MIRROR_WORD_MASK) != 0;
        if !picture_dirty && !mirror_dirty {
            return;
        }
        let Some(row) = store.try_row::<Svg>(node) else {
            ctx.remove_attr(node, "viewBox");
            ctx.remove_attr(node, "data-nv-mirror");
            ctx.clear_inner_html(node);
            return;
        };
        if picture_dirty {
            if let Some(pic) = store.resource::<SvgPicture>(row.picture()) {
                if pic.has_defs() {
                    let mut vb = String::with_capacity(24);
                    pic.write_view_box_into(&mut vb);
                    let mut inner = String::with_capacity(256);
                    Self::write_defs(pic, node, ctx.id_scope(), &mut inner);
                    ctx.set_attr(node, "viewBox", &vb);
                    ctx.set_inner_html(node, inner);
                } else {
                    let (vb, inner) = cached_svg_html(pic);
                    ctx.set_attr(node, "viewBox", &vb);
                    ctx.set_inner_html(node, inner.to_string());
                }
            } else {
                ctx.remove_attr(node, "viewBox");
                ctx.remove_attr(node, "data-nv-mirror");
                ctx.clear_inner_html(node);
                return;
            }
        }
        if mirror_dirty || picture_dirty {
            if row.mirror_directional() {
                ctx.set_attr(node, "data-nv-mirror", "directional");
            } else {
                ctx.remove_attr(node, "data-nv-mirror");
            }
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
        tx.edit::<Svg>(n).picture(Some(pic)).tint(tint);
        tx.commit_into(&mut ChangeSet::default());
        store
    }

    #[test]
    fn svg_web_uses_current_color_inherits_text_color_and_restyles_without_html_rewrite() {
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

        // Inner `<path>` markup uses `var(--nv-svg-tint,currentColor)` + `fill-opacity`, keeping fixed colors literal.
        assert!(
            dark_ssr.html.contains("fill=\"var(--nv-svg-tint,currentColor)\""),
            "{}",
            dark_ssr.html
        );
        assert!(dark_ssr.html.contains("fill-opacity=\"0.502\""), "{}", dark_ssr.html);
        assert!(
            dark_ssr.html.contains("stroke=\"var(--nv-svg-tint,currentColor)\""),
            "{}",
            dark_ssr.html
        );
        assert!(dark_ssr.html.contains("fill=\"#ef4444\""), "{}", dark_ssr.html);

        // Class CSS drives `--nv-svg-tint` only when tinted; untinted omits the rule so `<svg>` inherits `currentColor`.
        assert!(
            dark_ssr.style_css.contains("--nv-svg-tint:#f8fafc;"),
            "{}",
            dark_ssr.style_css
        );
        assert!(
            light_ssr.style_css.contains("--nv-svg-tint:#0f172a;"),
            "{}",
            light_ssr.style_css
        );
        assert!(
            !untinted_ssr.style_css.contains("--nv-svg-tint:"),
            "{}",
            untinted_ssr.style_css
        );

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

        // Untinted `<svg>` inside an ancestor with `Typography::color` inherits it; explicit `Svg::tint` overrides it
        // via `--nv-svg-tint` without colliding with `Typography::color` even when co-attached on the same node.
        let mut typo_svg = NodeStore::new();
        let mut tx = typo_svg.tx();
        let parent = tx.create();
        let inherited = tx.create();
        let overridden = tx.create();
        let co_attached_tinted = tx.create();
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[inherited, overridden, co_attached_tinted]);
        tx.edit::<Typography>(parent).color(Rgba::rgb(255, 0, 0));
        tx.edit::<Svg>(inherited).picture(Some(&pic)).tint(None);
        tx.edit::<Svg>(overridden)
            .picture(Some(&pic))
            .tint(Some(Rgba::rgb(15, 23, 42)));
        tx.edit::<Typography>(co_attached_tinted).color(Rgba::rgb(0, 128, 0));
        tx.edit::<Svg>(co_attached_tinted)
            .picture(Some(&pic))
            .tint(Some(Rgba::rgb(15, 23, 42)));
        tx.commit_into(&mut ChangeSet::default());
        let co_ssr = web.render_ssr(&typo_svg);
        assert!(co_ssr.style_css.contains("color:#ff0000;"), "{}", co_ssr.style_css);
        assert!(co_ssr.style_css.contains("color:#008000;"), "{}", co_ssr.style_css);
        assert!(co_ssr.style_css.contains("--nv-svg-tint:#0f172a;"), "{}", co_ssr.style_css);

        // Removing `Svg::tint` on a node with co-attached `Typography::color` emits ONLY
        // `--nv-svg-tint:unset;`, preserving the node's own `color:#008000;` so `currentColor` works.
        let mut co_base = NodeStore::new();
        {
            let mut tx = co_base.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Typography>(n).color(Rgba::rgb(0, 128, 0));
            tx.edit::<Svg>(n)
                .picture(Some(&pic))
                .tint(Some(Rgba::rgb(15, 23, 42)));
            tx.commit_into(&mut ChangeSet::default());
        }
        let mut co_variant = NodeStore::new();
        {
            let mut tx = co_variant.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Typography>(n).color(Rgba::rgb(0, 128, 0));
            tx.edit::<Svg>(n).picture(Some(&pic)).tint(None);
            tx.commit_into(&mut ChangeSet::default());
        }
        let co_overrides = ssr_style_overrides(&co_base, &co_variant, &reg).expect("same tree");
        assert_eq!(co_overrides.len(), 1, "{co_overrides:?}");
        assert_eq!(co_overrides[0].declarations, "--nv-svg-tint:unset;");
        assert!(
            !co_overrides[0].declarations.contains("color:unset"),
            "clearing Svg::tint must never unset co-attached Typography::color: {co_overrides:?}"
        );

        // Live tint-only mutation does not dirty `Svg::PICTURE`, so `commit_node` skips
        // re-serializing SVG inner HTML while CSS restyles `--nv-svg-tint:`.
        let mut live_store = NodeStore::new();
        let mut initial = ChangeSet::default();
        let icon = {
            let mut tx = live_store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Svg>(n)
                .picture(Some(&pic))
                .tint(Some(Rgba::rgb(248, 250, 252)));
            tx.commit_into(&mut initial);
            n
        };
        let initial_dirty = initial
            .table(Svg::slot())
            .and_then(|t| t.iter().find(|&(id, _)| id == icon))
            .map(|(_, w)| w)
            .unwrap_or(0);
        assert_ne!(initial_dirty & PICTURE_WORD_MASK, 0, "initial mount must dirty Svg::PICTURE");
        let before_ssr = web.render_ssr(&live_store);

        let mut retint = ChangeSet::default();
        {
            let mut tx = live_store.tx();
            tx.edit::<Svg>(icon).tint(Some(Rgba::rgb(15, 23, 42)));
            tx.commit_into(&mut retint);
        }
        let retint_dirty = retint
            .table(Svg::slot())
            .and_then(|t| t.iter().find(|&(id, _)| id == icon))
            .map(|(_, w)| w)
            .unwrap_or(0);
        assert_ne!(retint_dirty, 0, "tint edit must dirty the Svg table");
        assert_eq!(retint_dirty & PICTURE_WORD_MASK, 0, "tint-only edit must not dirty Svg::PICTURE");
        let after_ssr = web.render_ssr(&live_store);
        assert!(after_ssr.style_css.contains("--nv-svg-tint:#0f172a;"));
        assert!(before_ssr.html.contains("fill=\"var(--nv-svg-tint,currentColor)\""));
        assert!(after_ssr.html.contains("fill=\"var(--nv-svg-tint,currentColor)\""));
    }

    #[test]
    fn svg_web_scopes_defs_ids_per_node_to_prevent_url_collisions() {
        use nativeview_svg::{Affine2D, GradientStop, LinearGradient, SpreadMethod};

        let grad = LinearGradient {
            x1: 0.0,
            y1: 0.0,
            x2: 24.0,
            y2: 0.0,
            stops: Arc::from([
                GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
            ]),
            spread: SpreadMethod::Pad,
            transform: Affine2D::IDENTITY,
        };
        let pic = SvgPicture::new(
            (0.0, 0.0, 24.0, 24.0),
            vec![VectorShape::filled_gradient(
                vec![
                    VectorPathCmd::MoveTo(0.0, 0.0),
                    VectorPathCmd::LineTo(24.0, 0.0),
                    VectorPathCmd::LineTo(24.0, 24.0),
                    VectorPathCmd::Close,
                ],
                grad,
            )],
        );
        assert!(pic.has_defs());

        let mut store = NodeStore::new();
        let (n1, n2) = {
            let mut tx = store.tx();
            let a = tx.create();
            let b = tx.create();
            tx.set_children(NodeId::ROOT, &[a, b]);
            tx.edit::<Svg>(a).picture(Some(&pic));
            tx.edit::<Svg>(b).picture(Some(&pic));
            tx.commit_into(&mut ChangeSet::default());
            (a, b)
        };

        let mut web = WebBackend::new();
        web.register_table_system(SvgWebSystem);
        let ssr = web.render_ssr(&store);

        let p1 = SvgWebSystem::node_defs_prefix(n1);
        let p2 = SvgWebSystem::node_defs_prefix(n2);
        assert_ne!(p1, p2);
        assert!(ssr.html.contains(&format!("id=\"{p1}-g0\"")), "{}", ssr.html);
        assert!(ssr.html.contains(&format!("fill=\"url(#{p1}-g0)\"")), "{}", ssr.html);
        assert!(ssr.html.contains(&format!("id=\"{p2}-g0\"")), "{}", ssr.html);
        assert!(ssr.html.contains(&format!("fill=\"url(#{p2}-g0)\"")), "{}", ssr.html);
    }

    #[test]
    fn svg_web_emits_expanded_user_space_filter_region_and_full_illustration_defs() {
        use nativeview_svg::{
            Affine2D, DropShadow, FillRule, GradientStop, LayerEffect, RadialGradient,
            SpreadMethod, StrokeDash, SvgItem,
        };

        let rad = RadialGradient {
            cx: 50.0,
            cy: 50.0,
            r: 30.0,
            fx: 40.0,
            fy: 40.0,
            fr: 5.0,
            stops: Arc::from([
                GradientStop::new(0.0, ColorRgba::WHITE),
                GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
            ]),
            spread: SpreadMethod::Reflect,
            transform: Affine2D::new(1.2, 0.0, 0.0, 0.8, 0.0, 0.0),
        };
        let shape = VectorShape::filled_gradient(
            vec![
                VectorPathCmd::MoveTo(10.0, 10.0),
                VectorPathCmd::LineTo(90.0, 10.0),
                VectorPathCmd::LineTo(90.0, 90.0),
                VectorPathCmd::Close,
            ],
            rad,
        )
        .with_stroke(ColorRgba::BLACK, 2.0)
        .with_stroke_dash(StrokeDash::new(vec![(6.0, 3.0)], 1.5));

        let pic = SvgPicture::from_items(
            (0.0, 0.0, 100.0, 100.0),
            vec![SvgItem::Layer {
                effect: LayerEffect {
                    opacity: 0.8,
                    blur_sigma: 2.0,
                    drop_shadow: Some(DropShadow {
                        dx: 4.0,
                        dy: 6.0,
                        sigma: 3.0,
                        color: ColorRgba::rgba(0, 0, 0, 180),
                    }),
                },
                children: Arc::from([SvgItem::Clip {
                    path: Arc::from([
                        VectorPathCmd::MoveTo(5.0, 5.0),
                        VectorPathCmd::LineTo(95.0, 5.0),
                        VectorPathCmd::LineTo(95.0, 95.0),
                        VectorPathCmd::Close,
                    ]),
                    fill_rule: FillRule::EvenOdd,
                    children: Arc::from([SvgItem::Shape(shape)]),
                }]),
            }],
        );
        let store = svg_store(&pic, None);
        let mut web = WebBackend::new();
        web.register_table_system(SvgWebSystem);
        let ssr = web.render_ssr(&store);

        assert!(ssr.html.contains("filterUnits=\"userSpaceOnUse\""), "{}", ssr.html);
        assert!(ssr.html.contains("x=\"-19\" y=\"-21\" width=\"138\" height=\"142\""), "{}", ssr.html);
        assert!(ssr.html.contains("clip-rule=\"evenodd\""), "{}", ssr.html);
        assert!(ssr.html.contains("gradientTransform=\"matrix(1.2 0 0 0.8 0 0)\""), "{}", ssr.html);
        assert!(ssr.html.contains("stroke-dasharray=\"6 3\""), "{}", ssr.html);
        assert!(ssr.html.contains("stroke-dashoffset=\"1.5\""), "{}", ssr.html);
    }

    #[test]
    fn svg_web_emits_deduplicated_forced_colors_rules_for_dial_and_rotary_dial_slots() {
        let pic = SvgPicture::new(
            (0.0, 0.0, 24.0, 24.0),
            vec![VectorShape::stroked(
                vec![VectorPathCmd::MoveTo(2.0, 12.0), VectorPathCmd::LineTo(22.0, 12.0)],
                ColorRgba::rgb(10, 132, 255),
                4.0,
            )],
        );
        let mut store = NodeStore::new();
        {
            let mut tx = store.tx();
            let a = tx.create();
            let b = tx.create();
            tx.set_children(NodeId::ROOT, &[a, b]);
            tx.edit::<Svg>(a).picture(Some(&pic));
            tx.edit::<Svg>(b).picture(Some(&pic));
            tx.commit_into(&mut ChangeSet::default());
        }
        let mut web = WebBackend::new();
        web.register_table_system(SvgWebSystem);
        let ssr = web.render_ssr(&store);

        assert_eq!(
            ssr.style_css.matches("@media (forced-colors:active){:where(svg.nv[data-slot$=\"-track\"])").count(),
            1,
            "forced-colors SVG rule must be emitted once per document: {}",
            ssr.style_css
        );
        assert!(ssr.style_css.contains("stroke:CanvasText!important;stroke-opacity:1!important"));
        assert!(ssr.style_css.contains("stroke:Highlight!important;stroke-opacity:1!important"));
        assert!(ssr.style_css.contains("[data-slot=\"rotary-dial-thumb\"]"));
        assert!(ssr.style_css.contains("stroke:GrayText!important;stroke-opacity:1!important"));
    }
}
