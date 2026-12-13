//! Compile-time `usvg` lowering from full SVG (CSS `<style>`, `<symbol>`, `<use>`,
//! `gradientUnits`/`xlink:href` inheritance, nested transforms, `<clipPath>`, Figma `<filter>`
//! chains) into a canonical [`nativeview_svg::SvgPicture`].

use std::sync::Arc;

use nativeview_svg::macro_support::{parse_view_box, MAX_XML_DEPTH, MAX_XML_NODES};
use nativeview_svg::{
    view_box_transform, Affine2D, FillRule, SvgItem, SvgPicture, VectorPathCmd, VectorShape,
    MAX_SVG_CMDS, MAX_SVG_OPS, MAX_SVG_SCOPE_DEPTH, MAX_SVG_SHAPES,
};
use usvg::roxmltree::{Document, ParsingOptions};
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
    let parsed = parse_xml(markup)?;
    let normalized = normalize_paint_attributes(&parsed);
    let markup = normalized.as_deref().unwrap_or(markup);
    let doc = if normalized.is_some() { parse_xml(markup)? } else { parsed };
    let root = doc.root_element();
    if root.tag_name().name() != "svg"
        || !matches!(root.tag_name().namespace(), None | Some(SVG_NS))
    {
        return Err("root element is not <svg>".to_owned());
    }
    prescan_node(root, 0)?;
    let authored_box = root
        .attribute("viewBox")
        .map(parse_view_box)
        .transpose()
        .map_err(|e| e.to_string())?;
    let (tree, probe_b) = if !root.has_attribute("color") && contains_ascii_ci(markup, b"currentcolor") {
        // A presentation attribute has lower priority than inline and stylesheet colors.
        // Probe one document at a time and never enable usvg's default DTD parsing.
        let start = root.range().start;
        let offset = markup[start..]
            .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
            .ok_or("invalid SVG start tag")?;
        let probe = |color| {
            let (before, after) = markup.split_at(start + offset);
            let input = format!("{before} color=\"{color}\"{after}");
            parse_usvg(&parse_xml(&input)?)
        };
        (probe(SENTINEL_A_HEX)?, Some(probe(SENTINEL_B_HEX)?))
    } else {
        (parse_usvg(&doc)?, None)
    };

    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return Err(format!("invalid SVG viewport dimensions ({w}x{h})"));
    }

    // usvg bakes the root viewport into every absolute transform. NativeView fits the
    // picture at draw time, so undo that fit exactly once for paths, paints and scopes.
    let view_box = authored_box.unwrap_or((0.0, 0.0, w, h));
    let (scale, x, y) = view_box_transform(view_box, 0.0, 0.0, w, h)
        .ok_or("invalid SVG viewBox transform")?;
    let mut ctx = LowerCtx {
        to_view_box: Affine2D::new(1.0 / scale, 0.0, 0.0, 1.0 / scale, -x / scale, -y / scale),
        shape_count: 0,
        path_commands: 0,
    };
    let items = ctx.lower_group(tree.root(), probe_b.as_ref().map(Tree::root), 0)?;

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

fn parse_usvg(doc: &Document<'_>) -> Result<Tree, String> {
    let opt = Options {
        resources_dir: None,
        max_depth: MAX_XML_DEPTH as u32,
        ..Options::default()
    };
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    Tree::from_xmltree(doc, &opt, &resolvers).map_err(|e| format!("usvg parse error: {e}"))
}

fn parse_xml(markup: &str) -> Result<Document<'_>, String> {
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        ..Default::default()
    };
    Document::parse_with_options(markup, options).map_err(|e| format!("malformed SVG markup: {e}"))
}

/// usvg recognizes only the exact paint spelling `currentColor`. On the `color`
/// property itself it means inheritance. Normalize just these XML values, leaving
/// IDs, URLs, other styles and path data untouched. Copy at most once in source order.
fn normalize_paint_attributes(doc: &Document<'_>) -> Option<String> {
    fn keyword(name: &str, value: &str) -> Option<&'static str> {
        let canonical = match name {
            "color" => "inherit",
            "fill" | "stroke" | "stop-color" | "flood-color" => "currentColor",
            _ => return None,
        };
        value.trim().eq_ignore_ascii_case("currentColor").then_some(canonical)
    }

    let xml = doc.input_text();
    let mut out = String::new();
    let mut cursor = 0;
    let mut replace = |span: std::ops::Range<usize>, value: &str| {
        if &xml[span.clone()] != value {
            out.push_str(&xml[cursor..span.start]);
            out.push_str(value);
            cursor = span.end;
        }
    };
    let root = doc.root_element();
    for node in root.descendants().filter(|n| n.is_element()) {
        if !matches!(node.tag_name().namespace(), None | Some(SVG_NS)) {
            continue;
        }
        for attr in node.attributes().filter(|a| a.namespace().is_none()) {
            let name = attr.name();
            let value = attr.value();
            if node == root && name == "color"
                && (value.trim() == "inherit" || keyword(name, value).is_some())
            {
                // The probes supply the inherited color as a root presentation attribute.
                replace(attr.range(), "");
            } else if let Some(paint) = keyword(name, value) {
                replace(attr.range_value(), paint);
            } else if name == "style" {
                let span = attr.range_value();
                let mut start = span.start;
                for decl in xml[span].split(';') {
                    if let Some((property, raw)) = decl.split_once(':')
                        && let Some(paint) = keyword(property.trim(), raw)
                    {
                        replace(start + property.len() + 1..start + decl.len(), paint);
                    }
                    start += decl.len() + 1;
                }
            }
        }
    }
    if cursor == 0 {
        return None;
    }
    out.push_str(&xml[cursor..]);
    Some(out)
}

/// Scans the raw XML for elements `usvg` would silently discard when built without `text` or
/// external image loaders (`<text>`, `<image>`, `<foreignObject>`, `<script>`, SMIL animations).
fn prescan_node(node: usvg::roxmltree::Node<'_, '_>, depth: usize) -> Result<(), String> {
    if depth > MAX_XML_DEPTH {
        return Err(format!("SVG element nesting exceeds {MAX_XML_DEPTH}"));
    }
    if !matches!(node.tag_name().namespace(), None | Some(SVG_NS)) {
        return Ok(());
    }
    if node.attribute("display").is_some_and(|v| v.trim() == "none") {
        return Ok(());
    }
    let tag = node.tag_name().name();
    match tag {
        "text" | "tspan" | "textPath" | "image" | "feImage" | "foreignObject" | "script" | "animate"
        | "animateTransform" | "animateMotion" | "set" | "audio" | "video" | "iframe" => {
            return Err(format!("unsupported SVG element <{tag}>"));
        }
        _ => {}
    }
    if matches!(tag, "use" | "linearGradient" | "radialGradient")
        && node.attributes().any(|a| a.name() == "href" && !a.value().trim().starts_with('#'))
    {
        return Err(format!("external SVG reference on <{tag}>"));
    }
    for child in node.children().filter(|n| n.is_element()) {
        prescan_node(child, depth + 1)?;
    }
    Ok(())
}

fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle_lower.len())
        .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

struct LowerCtx {
    to_view_box: Affine2D,
    shape_count: usize,
    path_commands: usize,
}

impl LowerCtx {
    // Clip paths can be referenced by many groups, and stroke-before-fill can emit
    // two copies of a path. Bound their expansion before retaining the whole tree.
    // The encoder subsequently checks the exact op count including all paint and scope ops.
    fn count_commands(&mut self, count: usize) -> Result<(), String> {
        self.path_commands += count;
        if self.path_commands > MAX_SVG_OPS {
            return Err(format!("SVG path commands exceed the picture limit of {MAX_SVG_OPS} ops"));
        }
        Ok(())
    }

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

        let group_abs = self.to_view_box * to_affine(group.abs_transform());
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
            self.count_commands(path.len())?;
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

        let abs_affine = self.to_view_box * to_affine(path.abs_transform());
        let cmds = transform_ts_path(path.data(), abs_affine)?;
        if cmds.is_empty() {
            return Ok(());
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
        self.count_commands(shape.path.len())?;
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
        let base_tr = group_abs * to_affine(cp.transform());
        let mut cmds = Vec::new();
        let mut fill_rule: Option<FillRule> = None;
        collect_clip_group(cp.root(), base_tr, &mut cmds, &mut fill_rule)?;
        if cmds.is_empty() {
            return Ok(Vec::new());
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
                let tr = base_tr * to_affine(p.abs_transform());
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
                if out.len() + cmds.len() > MAX_SVG_CMDS {
                    return Err(format!("<clipPath> command count exceeds {MAX_SVG_CMDS}"));
                }
                out.extend(cmds);
            }
            Node::Image(_) => return Err("unsupported <image> inside <clipPath>".to_owned()),
            Node::Text(_) => return Err("unsupported <text> inside <clipPath>".to_owned()),
        }
    }
    Ok(())
}
