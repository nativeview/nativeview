//! Compile-time `usvg` lowering from full SVG (CSS `<style>`, `<symbol>`, `<use>`,
//! `gradientUnits`/`xlink:href` inheritance, nested transforms, `<clipPath>`, Figma `<filter>`
//! chains) into a canonical [`nativeview_svg::SvgPicture`].

use std::sync::Arc;

use nativeview_svg::{
    Affine2D, FillRule, SvgItem, SvgPicture, VectorPathCmd, VectorShape, MAX_SVG_CMDS,
    MAX_SVG_SCOPE_DEPTH, MAX_SVG_SHAPES,
};
use usvg::{
    BlendMode, ClipPath, Group, ImageHrefResolver, Node, Options, PaintOrder, Path as UsvgPath,
    Resolvers, Tree,
};

use crate::filter::lower_group_filters;
use crate::paint::{
    build_shape, lower_fill, lower_stroke, to_affine, transform_ts_path,
};

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const SENTINEL_A_HEX: &str = "#01fe02";
const SENTINEL_B_HEX: &str = "#fe01fd";

/// Parses `markup` with `usvg` (offline, zero system fonts) and lowers the simplified scene tree
/// into an [`SvgPicture`].
pub(crate) fn lower_via_usvg(markup: &str) -> Result<SvgPicture, String> {
    let root_has_color = prescan_unsupported_xml(markup)?;

    let (tree, probe_b) = if !root_has_color && contains_ascii_ci(markup, b"currentcolor") {
        let injected_a = inject_root_svg_color(markup, SENTINEL_A_HEX);
        let injected_b = inject_root_svg_color(markup, SENTINEL_B_HEX);
        match (injected_a, injected_b) {
            (Some(a), Some(b)) => (parse_usvg(&a)?, Some(parse_usvg(&b)?)),
            _ => (parse_usvg(markup)?, None),
        }
    } else {
        (parse_usvg(markup)?, None)
    };

    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return Err(format!("invalid SVG viewport dimensions ({w}x{h})"));
    }

    let mut ctx = LowerCtx { shape_count: 0 };
    let items = ctx.lower_group(tree.root(), probe_b.as_ref().map(Tree::root), 0)?;

    let view_box = (0.0, 0.0, w, h);
    if items.iter().all(|it| matches!(it, SvgItem::Shape(_))) {
        let mut shapes = Vec::with_capacity(items.len());
        for item in items {
            if let SvgItem::Shape(s) = item {
                shapes.push(s);
            }
        }
        Ok(SvgPicture::new(view_box, shapes))
    } else {
        Ok(SvgPicture::from_items(view_box, items))
    }
}

fn parse_usvg(markup: &str) -> Result<Tree, String> {
    let opt = Options {
        resources_dir: None,
        ..Options::default()
    };
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    Tree::from_str(markup, &opt, &resolvers).map_err(|e| format!("usvg parse error: {e}"))
}

fn xml_parse_options<'a>() -> usvg::roxmltree::ParsingOptions<'a> {
    usvg::roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 1 << 16,
        ..Default::default()
    }
}

/// Scans the raw XML for elements `usvg` would silently discard when built without `text` or
/// external image loaders (`<text>`, `<image>`, `<foreignObject>`, `<script>`, SMIL animations).
/// Returns whether the root `<svg>` element sets an explicit `color` presentation attribute.
fn prescan_unsupported_xml(markup: &str) -> Result<bool, String> {
    let doc = usvg::roxmltree::Document::parse_with_options(markup, xml_parse_options())
        .map_err(|e| format!("malformed SVG markup: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg"
        || !matches!(root.tag_name().namespace(), None | Some(SVG_NS))
    {
        return Err("root element is not <svg>".to_owned());
    }
    let root_has_color = root.has_attribute("color");
    prescan_node(root)?;
    Ok(root_has_color)
}

fn prescan_node(node: usvg::roxmltree::Node<'_, '_>) -> Result<(), String> {
    if !node.is_element() {
        return Ok(());
    }
    if !matches!(node.tag_name().namespace(), None | Some(SVG_NS)) {
        return Ok(());
    }
    if node.attribute("display").is_some_and(|v| v.trim() == "none") {
        return Ok(());
    }
    let tag = node.tag_name().name();
    match tag {
        "text" | "tspan" | "textPath" | "image" | "foreignObject" | "script" | "animate"
        | "animateTransform" | "animateMotion" | "set" | "audio" | "video" | "iframe" => {
            return Err(format!("unsupported SVG element <{tag}>"));
        }
        _ => {}
    }
    for child in node.children() {
        prescan_node(child)?;
    }
    Ok(())
}

fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle_lower.len())
        .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

/// Inserts ` color="<hex>"` into the root `<svg ...>` start tag (lowest CSS specificity, so
/// inline `style="color:..."` and CSS `<style>` rules override it as expected).
fn inject_root_svg_color(markup: &str, color_hex: &str) -> Option<String> {
    let doc = usvg::roxmltree::Document::parse_with_options(markup, xml_parse_options()).ok()?;
    let start = doc.root_element().range().start;
    let rest = markup.get(start..)?;
    if !rest.starts_with('<') {
        return None;
    }
    let rel = rest
        .bytes()
        .enumerate()
        .skip(1)
        .find(|&(_, b)| b.is_ascii_whitespace() || b == b'>' || b == b'/')
        .map(|(idx, _)| idx)?;
    let insert_at = start + rel;
    let mut out = String::with_capacity(markup.len() + color_hex.len() + 10);
    out.push_str(&markup[..insert_at]);
    out.push_str(" color=\"");
    out.push_str(color_hex);
    out.push('"');
    out.push_str(&markup[insert_at..]);
    Some(out)
}

struct LowerCtx {
    shape_count: usize,
}

impl LowerCtx {
    fn lower_group(
        &mut self,
        group: &Group,
        probe_b: Option<&Group>,
        scope_depth: usize,
    ) -> Result<Vec<SvgItem>, String> {
        if group.blend_mode() != BlendMode::Normal {
            return Err(format!(
                "unsupported mix-blend-mode `{}`",
                group.blend_mode()
            ));
        }
        if group.mask().is_some() {
            return Err("unsupported SVG element <mask>".to_owned());
        }
        let opacity = group.opacity().get();
        if opacity <= 0.0 {
            return Ok(Vec::new());
        }

        let group_abs = to_affine(group.abs_transform());
        let layers = if !group.filters().is_empty() || opacity < 1.0 {
            lower_group_filters(
                group.filters(),
                probe_b.map(Group::filters),
                opacity,
                group_abs,
            )?
        } else {
            Vec::new()
        };

        let clips = if let Some(clip) = group.clip_path() {
            lower_clip_chain(clip, group_abs)?
        } else {
            Vec::new()
        };
        if group.clip_path().is_some() && clips.is_empty() {
            return Ok(Vec::new());
        }

        let next_depth = scope_depth + layers.len() + clips.len();
        if next_depth > MAX_SVG_SCOPE_DEPTH {
            return Err(format!(
                "SVG clip/layer nesting depth exceeds {MAX_SVG_SCOPE_DEPTH}"
            ));
        }

        let probe_children = probe_b
            .filter(|gb| gb.children().len() == group.children().len())
            .map(Group::children);

        let mut items = Vec::new();
        for (idx, child) in group.children().iter().enumerate() {
            let child_b = probe_children.and_then(|c| c.get(idx));
            match child {
                Node::Group(g) => {
                    let gb = match child_b {
                        Some(Node::Group(gb)) => Some(gb.as_ref()),
                        _ => None,
                    };
                    items.extend(self.lower_group(g, gb, next_depth)?);
                }
                Node::Path(p) => {
                    let pb = match child_b {
                        Some(Node::Path(pb)) => Some(pb.as_ref()),
                        _ => None,
                    };
                    self.lower_path(p, pb, &mut items)?;
                }
                Node::Image(_) => return Err("unsupported SVG element <image>".to_owned()),
                Node::Text(_) => return Err("unsupported SVG element <text>".to_owned()),
            }
        }

        if items.is_empty() {
            return Ok(items);
        }

        // Apply filters/opacity layers innermost-first, then clip paths (outermost clips last).
        for effect in layers {
            if effect.is_active() {
                items = vec![SvgItem::Layer {
                    effect,
                    children: Arc::from(items),
                }];
            }
        }
        for (path, fill_rule) in clips {
            items = vec![SvgItem::Clip {
                path: Arc::from(path),
                fill_rule,
                children: Arc::from(items),
            }];
        }

        Ok(items)
    }

    fn lower_path(
        &mut self,
        path: &UsvgPath,
        probe_b: Option<&UsvgPath>,
        out: &mut Vec<SvgItem>,
    ) -> Result<(), String> {
        if !path.is_visible() || (path.fill().is_none() && path.stroke().is_none()) {
            return Ok(());
        }

        let abs_affine = to_affine(path.abs_transform());
        let cmds = transform_ts_path(path.data(), abs_affine)?;
        if cmds.is_empty() {
            return Ok(());
        }
        if cmds.len() > MAX_SVG_CMDS {
            return Err(format!(
                "SVG path command count ({}) exceeds {MAX_SVG_CMDS}",
                cmds.len()
            ));
        }

        let fill_lowered = match path.fill() {
            Some(fill) => Some(lower_fill(
                fill,
                probe_b.and_then(UsvgPath::fill),
                abs_affine,
            )?),
            None => None,
        };
        let stroke_lowered = match path.stroke() {
            Some(stroke) => lower_stroke(
                stroke,
                probe_b.and_then(UsvgPath::stroke),
                abs_affine,
            )?,
            None => None,
        };

        let fill_active = fill_lowered.as_ref().is_some_and(|f| !f.paint.is_none());
        let stroke_active = stroke_lowered.as_ref().is_some_and(|s| !s.paint.is_none());
        if !fill_active && !stroke_active {
            return Ok(());
        }

        let path_arc: Arc<[VectorPathCmd]> = Arc::from(cmds);

        match (path.paint_order(), fill_lowered, stroke_lowered) {
            (PaintOrder::StrokeAndFill, Some(f), Some(s))
                if !f.paint.is_none() && !s.paint.is_none() =>
            {
                self.push_shape(out, build_shape(Arc::clone(&path_arc), None, Some(s)))?;
                self.push_shape(out, build_shape(path_arc, Some(f), None))?;
            }
            (_, f, s) => {
                let f = f.filter(|x| !x.paint.is_none());
                let s = s.filter(|x| !x.paint.is_none());
                self.push_shape(out, build_shape(path_arc, f, s))?;
            }
        }
        Ok(())
    }

    fn push_shape(&mut self, out: &mut Vec<SvgItem>, shape: VectorShape) -> Result<(), String> {
        self.shape_count += 1;
        if self.shape_count > MAX_SVG_SHAPES {
            return Err(format!("SVG shape count exceeds {MAX_SVG_SHAPES}"));
        }
        out.push(SvgItem::Shape(shape));
        Ok(())
    }
}

/// Lowers a `<clipPath>` (and any chained `clip-path` intersection on the `<clipPath>` itself)
/// into a list of `(cmds, fill_rule)` clip scopes in viewBox coordinates.
fn lower_clip_chain(
    clip: &ClipPath,
    group_abs: Affine2D,
) -> Result<Vec<(Vec<VectorPathCmd>, FillRule)>, String> {
    let mut chain = Vec::new();
    let mut current = Some(clip);
    let mut depth = 0usize;
    while let Some(cp) = current {
        depth += 1;
        if depth > MAX_SVG_SCOPE_DEPTH {
            return Err(format!(
                "chained <clipPath> nesting exceeds {MAX_SVG_SCOPE_DEPTH}"
            ));
        }
        let base_tr = group_abs.mul(to_affine(cp.transform()));
        let mut cmds = Vec::new();
        let mut fill_rule: Option<FillRule> = None;
        collect_clip_group(cp.root(), base_tr, &mut cmds, &mut fill_rule)?;
        if cmds.is_empty() {
            return Ok(Vec::new());
        }
        if cmds.len() > MAX_SVG_CMDS {
            return Err(format!(
                "<clipPath> command count ({}) exceeds {MAX_SVG_CMDS}",
                cmds.len()
            ));
        }
        chain.push((cmds, fill_rule.unwrap_or(FillRule::NonZero)));
        current = cp.clip_path();
    }
    Ok(chain)
}

fn collect_clip_group(
    group: &Group,
    base_tr: Affine2D,
    out: &mut Vec<VectorPathCmd>,
    fill_rule: &mut Option<FillRule>,
) -> Result<(), String> {
    if group.clip_path().is_some() {
        return Err("unsupported nested clip-path inside <clipPath> child".to_owned());
    }
    if group.mask().is_some() {
        return Err("unsupported <mask> inside <clipPath>".to_owned());
    }
    for child in group.children() {
        match child {
            Node::Group(g) => collect_clip_group(g, base_tr, out, fill_rule)?,
            Node::Path(p) => {
                if !p.is_visible() {
                    continue;
                }
                let tr = base_tr.mul(to_affine(p.abs_transform()));
                let cmds = transform_ts_path(p.data(), tr)?;
                if cmds.is_empty() {
                    continue;
                }
                let rule = p.fill().map_or(FillRule::NonZero, |f| match f.rule() {
                    usvg::FillRule::NonZero => FillRule::NonZero,
                    usvg::FillRule::EvenOdd => FillRule::EvenOdd,
                });
                match *fill_rule {
                    None => *fill_rule = Some(rule),
                    Some(prev) if prev == rule => {}
                    Some(_) => {
                        return Err(
                            "unsupported mixed clip-rule (nonzero + evenodd) inside one <clipPath>"
                                .to_owned(),
                        );
                    }
                }
                out.extend(cmds);
                if out.len() > MAX_SVG_CMDS {
                    return Err(format!("<clipPath> command count exceeds {MAX_SVG_CMDS}"));
                }
            }
            Node::Image(_) => return Err("unsupported <image> inside <clipPath>".to_owned()),
            Node::Text(_) => return Err("unsupported <text> inside <clipPath>".to_owned()),
        }
    }
    Ok(())
}
