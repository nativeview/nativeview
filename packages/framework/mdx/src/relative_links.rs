//! Resolves page-relative link targets (`./setup`, `../camera`, `guide.mdx#install`) into absolute
//! site routes at compile time, so every consumer (renderers, validation, soft navigation) sees one
//! canonical `/route#anchor` form regardless of whether the page is an `index` file.

use crate::ast::{Block, ComponentNode, DirectiveBlock, Inline, PropValue};

/// Directory route that relative links on the page compiled from `source_path` at `route` resolve
/// against, with a trailing `/`: an `index` file is its own directory (`/camera/` for
/// `camera/index.mdx`), any other file sits in its parent (`/camera/` for `camera/setup.mdx`).
pub fn link_base(route: &str, source_path: &str) -> String {
    let file = source_path.rsplit('/').next().unwrap_or(source_path);
    let stem = file.split('.').next().unwrap_or(file);
    let route = route.trim_end_matches('/');
    if stem == "index" {
        return format!("{route}/");
    }
    match route.rfind('/') {
        Some(slash) => route[..=slash].to_string(),
        None => String::from("/"),
    }
}

/// Absolute route for a page-relative `href` against `base` (from [`link_base`]); `None` when
/// `href` is already absolute, a same-page anchor, or carries a URL scheme.
pub fn resolve_relative_href(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with(['/', '#', '?']) || has_scheme(href) {
        return None;
    }
    let (path, anchor) = match href.split_once('#') {
        Some((p, a)) => (p, Some(a)),
        None => (href, None),
    };
    let mut segments: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(seg),
        }
    }
    if let Some(last) = segments.last_mut() {
        let stem = last
            .strip_suffix(".mdx")
            .or_else(|| last.strip_suffix(".md"))
            .unwrap_or(last);
        *last = stem;
        if *last == "index" {
            segments.pop();
        }
    }
    let mut out = String::with_capacity(href.len() + base.len() + 1);
    for seg in &segments {
        out.push('/');
        out.push_str(seg);
    }
    if out.is_empty() {
        out.push('/');
    }
    if let Some(anchor) = anchor.filter(|a| !a.is_empty()) {
        out.push('#');
        out.push_str(anchor);
    }
    Some(out)
}

fn has_scheme(href: &str) -> bool {
    href.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    })
}

/// Rewrites every relative link target in `blocks` (inline links, `:::cards` hrefs, component
/// `href` props) into an absolute route against `base`.
pub fn resolve_relative_links(blocks: &mut [Block], base: &str) {
    let fix = |href: &mut String| {
        if let Some(abs) = resolve_relative_href(base, href) {
            *href = abs;
        }
    };
    walk_blocks(blocks, &fix);
}

fn walk_blocks(blocks: &mut [Block], fix: &impl Fn(&mut String)) {
    for block in blocks {
        match block {
            Block::Heading { content, .. } | Block::Paragraph { content, .. } => {
                walk_inlines(content, fix)
            }
            Block::List { items, .. } => items
                .iter_mut()
                .for_each(|i| walk_blocks(&mut i.blocks, fix)),
            Block::Table { headers, rows, .. } => {
                headers
                    .iter_mut()
                    .chain(rows.iter_mut().flatten())
                    .for_each(|cell| walk_inlines(cell, fix));
            }
            Block::Blockquote { blocks, .. } => walk_blocks(blocks, fix),
            Block::Directive(dir) => match dir {
                DirectiveBlock::Callout { blocks, .. }
                | DirectiveBlock::Demo { blocks, .. }
                | DirectiveBlock::Custom { blocks, .. } => walk_blocks(blocks, fix),
                DirectiveBlock::Tabs { items, .. } => items
                    .iter_mut()
                    .for_each(|i| walk_blocks(&mut i.blocks, fix)),
                DirectiveBlock::Steps { items, .. } => items
                    .iter_mut()
                    .for_each(|i| walk_blocks(&mut i.blocks, fix)),
                DirectiveBlock::Cards { items, .. } => {
                    for item in items {
                        if let Some(href) = item.href.as_mut() {
                            fix(href);
                        }
                        walk_blocks(&mut item.blocks, fix);
                    }
                }
            },
            Block::Component(comp) => walk_component(comp, fix),
            Block::Details {
                summary, blocks, ..
            } => {
                walk_inlines(summary, fix);
                walk_blocks(blocks, fix);
            }
            Block::CodeBlock(_) | Block::Math { .. } | Block::ThematicBreak { .. } => {}
        }
    }
}

fn walk_inlines(inlines: &mut [Inline], fix: &impl Fn(&mut String)) {
    for inline in inlines {
        match inline {
            Inline::Strong(c)
            | Inline::Emphasis(c)
            | Inline::Strikethrough(c)
            | Inline::Underline(c)
            | Inline::Highlight(c)
            | Inline::Kbd(c)
            | Inline::Subscript(c)
            | Inline::Superscript(c) => {
                walk_inlines(c, fix)
            }
            Inline::Link { text, url, .. } => {
                fix(url);
                walk_inlines(text, fix);
            }
            Inline::InlineComponent(comp) => walk_component(comp, fix),
            Inline::Image { .. }
            | Inline::Autolink { .. }
            | Inline::Text(_)
            | Inline::Code(_)
            | Inline::Math(_)
            | Inline::HardBreak => {}
        }
    }
}

fn walk_component(comp: &mut ComponentNode, fix: &impl Fn(&mut String)) {
    for prop in &mut comp.props {
        if prop.name == "href"
            && let PropValue::String(href) = &mut prop.value
        {
            fix(href);
        }
    }
    walk_blocks(&mut comp.children, fix);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_document;

    #[test]
    fn index_files_are_their_own_directory() {
        assert_eq!(
            link_base("/modules/camera", "modules/camera/index.mdx"),
            "/modules/camera/"
        );
        assert_eq!(
            link_base("/modules/camera/setup", "modules/camera/setup.mdx"),
            "/modules/camera/"
        );
        assert_eq!(link_base("/", "index.md"), "/");
        assert_eq!(link_base("/quickstart", "quickstart.mdx"), "/");
    }

    #[test]
    fn relative_hrefs_join_normalize_and_keep_anchors() {
        let base = "/modules/app-scene/";
        let cases = [
            (
                "getting-started",
                Some("/modules/app-scene/getting-started"),
            ),
            (
                "./surfaces#flyouts",
                Some("/modules/app-scene/surfaces#flyouts"),
            ),
            ("../camera/index.mdx", Some("/modules/camera")),
            ("setup.md#", Some("/modules/app-scene/setup")),
            ("../../../../x", Some("/x")),
            ("..", Some("/modules")),
            ("/abs", None),
            ("#here", None),
            ("https://a.b", None),
            ("mailto:a@b.c", None),
            ("", None),
        ];
        for (href, want) in cases {
            assert_eq!(resolve_relative_href(base, href).as_deref(), want, "{href}");
        }
    }

    #[test]
    fn compile_rewrites_links_cards_and_component_hrefs() {
        let src = "[a](./b) [c](d#e) [f](/g)\n\n:::cards\n- [Card](h)\n:::\n\n<Card title=\"T\" href=\"../i\" />\n";
        let page = compile_document("/x/y", "x/y/index.mdx", src);
        let dump = format!("{:?}", page.blocks);
        for want in ["\"/x/y/b\"", "\"/x/y/d#e\"", "\"/g\"", "\"/x/i\""] {
            assert!(dump.contains(want), "{want} in {dump}");
        }
    }
}
