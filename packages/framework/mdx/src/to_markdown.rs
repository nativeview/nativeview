//! Compiled MDX AST ([`Block`] / [`Inline`]) → plain CommonMark/GFM serializer, shared by the
//! static site's `<route>.md` twins and the docs app's Copy .md action.
//!
//! Interactive components (`<LiveDemo>`, `<ModuleBento>`, a page's frontmatter `stage`) never
//! leak as raw tags: [`RenderContext`] replaces them with factual text, source code, or link
//! lists, and layout
//! components (`Tabs`, `Steps`, `Cards`, `Callout`, `ApiTable`) flatten into standard Markdown.

use crate::{
    CompiledPage,
    Block, CalloutKind, CardItem, CodeBlock, ComponentNode, DirectiveBlock, Inline, MdxTableAlign,
    PropValue,
};

/// Site-specific hooks the serializer needs: URL resolution and replacements for interactive
/// embeds.
pub trait RenderContext {
    /// Absolute URL for a link target written in the page (content route, anchor, or external URL).
    fn link(&self, url: &str) -> String;
    /// Absolute URL for an image or asset path.
    fn asset(&self, url: &str) -> String;
    /// Markdown replacing a live demo embed (`<LiveDemo>`, `:::demo`).
    fn demo(&self, id: &str, title: Option<&str>, code: Option<&str>) -> String;
    /// Markdown replacing `<ModuleBento id>`; empty when the bento is purely visual.
    fn bento(&self, id: &str) -> String;
}

/// Escapes plain text (frontmatter, component props, text runs) so `Vec<T>` or `<Executable>`
/// stays text instead of parsing as an HTML tag (without double-escaping `\<Tag>`).
pub fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut backslashes = 0usize;
    for c in text.chars() {
        if c == '<' && backslashes % 2 == 0 {
            out.push('\\');
        }
        out.push(c);
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
    }
    out
}

/// Escapes `]` in a Markdown link/image label so brackets never prematurely close `[...]`.
pub fn escape_link_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut backslashes = 0usize;
    for c in label.chars() {
        if c == ']' && backslashes % 2 == 0 {
            out.push('\\');
        }
        out.push(c);
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
    }
    out
}

fn format_link_dest(url: &str) -> String {
    if url.chars().any(|c| c.is_whitespace() || c == ')' || c == '(') {
        format!("<{}>", url.replace('>', "%3E"))
    } else {
        url.to_owned()
    }
}

/// Collapses all whitespace runs (newlines included) to single spaces.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// [`one_line`] escaped for Markdown prose.
pub fn plain(text: &str) -> String {
    escape_text(&one_line(text))
}

/// A page as standalone Markdown: `# <title>`, an optional `URL: <url>` line, the description as
/// a quote, then the body (its own leading H1 dropped, since the title replaces it).
pub fn render_page(page: &CompiledPage, url: Option<&str>, ctx: &dyn RenderContext) -> String {
    let mut md = format!("# {}\n", plain(&page.title));
    if let Some(url) = url {
        md.push_str(&format!("\nURL: {url}\n"));
    }
    let description = plain(&page.description);
    if !description.is_empty() {
        md.push_str(&format!("\n> {description}\n"));
    }
    let body_blocks = match page.blocks.first() {
        Some(Block::Heading { level: 1, .. }) => &page.blocks[1..],
        _ => &page.blocks[..],
    };
    let stage = page.frontmatter.stage().map(|id| ctx.demo(id, None, None));
    let body = join_blocks([render_blocks(body_blocks, ctx)].into_iter().chain(stage));
    if !body.is_empty() {
        md.push('\n');
        md.push_str(&body);
        md.push('\n');
    }
    md
}

/// Serializes `blocks` as Markdown, one blank line between blocks.
pub fn render_blocks(blocks: &[Block], ctx: &dyn RenderContext) -> String {
    join_blocks(blocks.iter().map(|b| render_block(b, ctx)))
}

fn join_blocks(parts: impl Iterator<Item = String>) -> String {
    let parts: Vec<String> = parts
        .map(|p| p.trim_end().to_owned())
        .filter(|p| !p.trim().is_empty())
        .collect();
    parts.join("\n\n")
}

fn render_block(block: &Block, ctx: &dyn RenderContext) -> String {
    match block {
        Block::Heading { level, content, .. } => {
            format!("{} {}", "#".repeat(usize::from((*level).clamp(1, 6))), render_inlines(content, ctx))
        }
        Block::Paragraph { content, .. } => render_inlines(content, ctx),
        Block::CodeBlock(code) => render_code_block(code),
        Block::Math { latex, .. } => format!("$$\n{}\n$$", latex.trim()),
        Block::List {
            ordered,
            start,
            items,
            ..
        } => items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let task = match item.checked {
                    Some(true) => "[x] ",
                    Some(false) => "[ ] ",
                    None => "",
                };
                let marker = if *ordered {
                    format!("{}. ", start + i)
                } else {
                    String::from("- ")
                };
                list_item(&format!("{marker}{task}"), marker.len(), &render_item_blocks(&item.blocks, ctx))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Block::Table {
            alignments,
            headers,
            rows,
            ..
        } => render_table(alignments, headers, rows, ctx),
        Block::Blockquote { blocks, .. } => quote(&render_blocks(blocks, ctx)),
        Block::ThematicBreak { .. } => String::from("---"),
        Block::Directive(directive) => render_directive(directive, ctx),
        Block::Component(node) => render_component(node, ctx),
        Block::Details {
            summary,
            blocks,
            open,
            ..
        } => {
            let attr = if *open { " open" } else { "" };
            let head = render_inlines(summary, ctx);
            let body = render_blocks(blocks, ctx);
            if body.is_empty() {
                format!("<details{attr}>\n<summary>{head}</summary>\n</details>")
            } else {
                format!("<details{attr}>\n<summary>{head}</summary>\n\n{body}\n</details>")
            }
        }
    }
}

/// Blocks of one list item: a nested list follows its paragraph without a blank line (tight).
fn render_item_blocks(blocks: &[Block], ctx: &dyn RenderContext) -> String {
    let mut out = String::new();
    for block in blocks {
        let part = render_block(block, ctx);
        if part.trim().is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str(if matches!(block, Block::List { .. }) { "\n" } else { "\n\n" });
        }
        out.push_str(part.trim_end());
    }
    out
}

/// `marker` on the first line, continuation lines indented by `indent` spaces.
fn list_item(marker: &str, indent: usize, body: &str) -> String {
    let pad = " ".repeat(indent);
    let mut out = String::from(marker);
    for (i, line) in body.lines().enumerate() {
        if i > 0 {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(&pad);
            }
        }
        out.push_str(line);
    }
    out
}

fn quote(body: &str) -> String {
    body.lines()
        .map(|line| if line.is_empty() { String::from(">") } else { format!("> {line}") })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Longest run of `ch` in `text`.
fn longest_run(text: &str, ch: char) -> usize {
    let (mut best, mut cur) = (0, 0);
    for c in text.chars() {
        cur = if c == ch { cur + 1 } else { 0 };
        best = best.max(cur);
    }
    best
}

/// Fenced code block whose fence is longer than any backtick run inside `code`.
pub fn fenced(lang: &str, code: &str) -> String {
    let fence = "`".repeat(longest_run(code, '`').max(2) + 1);
    format!("{fence}{lang}\n{}\n{fence}", code.trim_end_matches('\n'))
}

fn render_code_block(code: &CodeBlock) -> String {
    // `rust,no_run` / `rust,ignore` are rustdoc test attributes, not languages.
    let lang = code
        .lang
        .as_deref()
        .and_then(|l| l.split(',').next())
        .unwrap_or_default();
    let body = fenced(lang, &code.code);
    match &code.title {
        Some(title) if !title.trim().is_empty() => format!("**{}**\n\n{body}", escape_text(title.trim())),
        _ => body,
    }
}

fn render_table(
    alignments: &[MdxTableAlign],
    headers: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    ctx: &dyn RenderContext,
) -> String {
    let row = |cells: &[Vec<Inline>]| {
        let cells: Vec<String> = cells.iter().map(|c| table_cell(c, ctx)).collect();
        format!("| {} |", cells.join(" | "))
    };
    let separator: Vec<&str> = (0..headers.len())
        .map(|i| match alignments.get(i).copied().unwrap_or(MdxTableAlign::Unset) {
            MdxTableAlign::Unset => "---",
            MdxTableAlign::Left => ":---",
            MdxTableAlign::Center => ":---:",
            MdxTableAlign::Right => "---:",
        })
        .collect();
    let mut lines = vec![row(headers), format!("| {} |", separator.join(" | "))];
    lines.extend(rows.iter().map(|r| row(r)));
    lines.join("\n")
}

/// One GFM table cell: inlines on one line, `|` escaped (also inside code spans).
pub fn table_cell(cell: &[Inline], ctx: &dyn RenderContext) -> String {
    let text = render_inlines(cell, ctx).replace("\\\n", " ").replace('\n', " ");
    // Pipes inside code spans are escaped too: GFM splits cells before parsing inlines.
    let mut out = String::with_capacity(text.len());
    let mut backslashes = 0usize;
    for c in text.chars() {
        if c == '|' && backslashes % 2 == 0 {
            out.push('\\');
        }
        out.push(c);
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
    }
    out
}

fn callout_label(kind: CalloutKind) -> &'static str {
    match kind {
        CalloutKind::Tip => "Tip",
        CalloutKind::Info => "Info",
        CalloutKind::Warning => "Warning",
        CalloutKind::Danger => "Danger",
        CalloutKind::Note => "Note",
    }
}

fn render_callout(kind: CalloutKind, title: Option<&str>, blocks: &[Block], ctx: &dyn RenderContext) -> String {
    let label = callout_label(kind);
    let head = match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => format!("**{label}: {}**", escape_text(t)),
        None => format!("**{label}:**"),
    };
    let body = render_blocks(blocks, ctx);
    quote(&join_blocks([head, body].into_iter()))
}

/// Bold label followed by its body (tabs, steps outside a sequence, titled tables).
fn labeled(label: Option<&str>, body: String) -> String {
    match label.map(str::trim).filter(|l| !l.is_empty()) {
        Some(label) => join_blocks([format!("**{}**", escape_text(label)), body].into_iter()),
        None => body,
    }
}

fn render_card(title: &str, href: Option<&str>, description: Option<&str>, body: String, ctx: &dyn RenderContext) -> String {
    let title = escape_text(title.trim());
    let head = match href {
        Some(h) => format!("[**{}**]({})", escape_link_label(&title), format_link_dest(&ctx.link(h))),
        None => format!("**{title}**"),
    };
    let head = match description.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => format!("{head}: {}", escape_text(d)),
        None => head,
    };
    list_item("- ", 2, &join_blocks([head, body].into_iter()))
}

fn render_directive(directive: &DirectiveBlock, ctx: &dyn RenderContext) -> String {
    match directive {
        DirectiveBlock::Callout { kind, title, blocks, .. } => {
            render_callout(*kind, title.as_deref(), blocks, ctx)
        }
        DirectiveBlock::Tabs { items, .. } => join_blocks(
            items
                .iter()
                .map(|tab| labeled(Some(&tab.label), render_blocks(&tab.blocks, ctx))),
        ),
        DirectiveBlock::Steps { items, .. } => items
            .iter()
            .enumerate()
            .map(|(i, step)| {
                let marker = format!("{}. ", i + 1);
                let body = labeled(Some(&step.title), render_blocks(&step.blocks, ctx));
                list_item(&marker, marker.len(), &body)
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
        DirectiveBlock::Cards { items, .. } => items
            .iter()
            .map(|card: &CardItem| {
                render_card(
                    &card.title,
                    card.href.as_deref(),
                    card.description.as_deref(),
                    render_blocks(&card.blocks, ctx),
                    ctx,
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        DirectiveBlock::Demo { id, title, blocks, .. } => join_blocks(
            [ctx.demo(id, title.as_deref(), None), render_blocks(blocks, ctx)].into_iter(),
        ),
        DirectiveBlock::Custom { blocks, .. } => render_blocks(blocks, ctx),
    }
}

fn render_component(node: &ComponentNode, ctx: &dyn RenderContext) -> String {
    let children = || render_blocks(&node.children, ctx);
    match node.name.as_str() {
        "Callout" => render_callout(
            CalloutKind::parse(node.prop_str("kind").unwrap_or("note")),
            node.prop_str("title"),
            &node.children,
            ctx,
        ),
        "Tab" => labeled(node.prop_str("label"), children()),
        "Step" => labeled(node.prop_str("title"), children()),
        "Tabs" => children(),
        "CodeGroup" => labeled(node.prop_str("title"), children()),
        "ApiTable" => labeled(
            node.prop_str("title"),
            join_blocks(
                [
                    node.prop_str("caption").map(escape_text).unwrap_or_default(),
                    children(),
                ]
                .into_iter(),
            ),
        ),
        "Steps" => {
            let start = match node.prop("start") {
                Some(PropValue::Int(n)) => usize::try_from(*n).unwrap_or(1),
                _ => 1,
            };
            let mut n = start;
            join_blocks(node.children.iter().map(|child| match child {
                Block::Component(step) if step.name == "Step" => {
                    let marker = format!("{n}. ");
                    n += 1;
                    let body = labeled(step.prop_str("title"), render_blocks(&step.children, ctx));
                    list_item(&marker, marker.len(), &body)
                }
                other => render_block(other, ctx),
            }))
        }
        "Cards" => node
            .children
            .iter()
            .map(|child| match child {
                Block::Component(card) if card.name == "Card" => render_card_node(card, ctx),
                other => render_block(other, ctx),
            })
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        "Card" => render_card_node(node, ctx),
        "LiveDemo" | "Demo" => join_blocks(
            [
                ctx.demo(
                    node.prop_str("id").unwrap_or_default(),
                    node.prop_str("title"),
                    node.prop_str("code"),
                ),
                children(),
            ]
            .into_iter(),
        ),
        "ModuleBento" => ctx.bento(node.prop_str("id").unwrap_or_default()),
        "Kbd" | "Badge" => render_inline_component(node, ctx),
        _ => children(),
    }
}

fn render_card_node(card: &ComponentNode, ctx: &dyn RenderContext) -> String {
    render_card(
        card.prop_str("title").unwrap_or_default(),
        card.prop_str("href"),
        card.prop_str("description"),
        render_blocks(&card.children, ctx),
        ctx,
    )
}

fn render_inline_component(node: &ComponentNode, ctx: &dyn RenderContext) -> String {
    match node.name.as_str() {
        "Kbd" => code_span(node.prop_str("keys").unwrap_or_default().trim()),
        "Badge" => {
            let label = node.prop_str("label").unwrap_or_default().trim();
            if label.is_empty() {
                String::new()
            } else {
                format!("**{}**", escape_text(label))
            }
        }
        _ => render_component(node, ctx).replace('\n', " "),
    }
}

/// Inline code span whose backtick fence is longer than any run inside `code` (empty for empty
/// code).
pub fn code_span(code: &str) -> String {
    if code.is_empty() {
        return String::new();
    }
    let ticks = "`".repeat(longest_run(code, '`') + 1);
    let needs_pad = code.starts_with('`')
        || code.ends_with('`')
        || (code.starts_with(' ') && code.ends_with(' ') && code.chars().any(|c| c != ' '));
    if needs_pad {
        format!("{ticks} {code} {ticks}")
    } else {
        format!("{ticks}{code}{ticks}")
    }
}

/// Serializes inline content (emphasis, code spans, links with resolved absolute URLs).
pub fn render_inlines(inlines: &[Inline], ctx: &dyn RenderContext) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(text) => out.push_str(&escape_text(text)),
            Inline::Strong(c) => out.push_str(&format!("**{}**", render_inlines(c, ctx))),
            Inline::Emphasis(c) => out.push_str(&format!("*{}*", render_inlines(c, ctx))),
            Inline::Strikethrough(c) => out.push_str(&format!("~~{}~~", render_inlines(c, ctx))),
            Inline::Underline(c) => out.push_str(&format!("<u>{}</u>", render_inlines(c, ctx))),
            Inline::Highlight(c) => {
                out.push_str(&format!("<mark>{}</mark>", render_inlines(c, ctx)))
            }
            Inline::Kbd(c) => out.push_str(&format!("<kbd>{}</kbd>", render_inlines(c, ctx))),
            Inline::Subscript(c) => out.push_str(&format!("<sub>{}</sub>", render_inlines(c, ctx))),
            Inline::Superscript(c) => {
                out.push_str(&format!("<sup>{}</sup>", render_inlines(c, ctx)))
            }
            Inline::Code(code) => out.push_str(&code_span(code)),
            Inline::Math(latex) => out.push_str(&format!("${latex}$")),
            Inline::Link { text, url, title, .. } => {
                out.push_str(&format!(
                    "[{}]({}{})",
                    escape_link_label(&render_inlines(text, ctx)),
                    format_link_dest(&ctx.link(url)),
                    link_title(title.as_deref())
                ));
            }
            Inline::Image {
                alt,
                url,
                title,
                width,
                height,
                ..
            } => {
                let resolved = ctx.asset(url);
                if width.is_some() || height.is_some() {
                    let esc_attr = |s: &str| {
                        s.replace('&', "&amp;")
                            .replace('"', "&quot;")
                            .replace('<', "&lt;")
                            .replace('>', "&gt;")
                    };
                    out.push_str(&format!("<img src=\"{}\"", esc_attr(&resolved)));
                    if !alt.is_empty() {
                        out.push_str(&format!(" alt=\"{}\"", esc_attr(alt)));
                    }
                    if let Some(t) = title.as_deref().filter(|t| !t.is_empty()) {
                        out.push_str(&format!(" title=\"{}\"", esc_attr(t)));
                    }
                    if let Some(w) = width {
                        out.push_str(&format!(" width=\"{w}\""));
                    }
                    if let Some(h) = height {
                        out.push_str(&format!(" height=\"{h}\""));
                    }
                    out.push_str(" />");
                } else {
                    out.push_str(&format!(
                        "![{}]({}{})",
                        escape_link_label(&escape_text(alt)),
                        format_link_dest(&resolved),
                        link_title(title.as_deref())
                    ));
                }
            }
            Inline::Autolink { url, .. } => out.push_str(&format!("<{url}>")),
            Inline::HardBreak => out.push_str("\\\n"),
            Inline::InlineComponent(node) => out.push_str(&render_inline_component(node, ctx)),
        }
    }
    out
}

fn link_title(title: Option<&str>) -> String {
    title
        .filter(|t| !t.is_empty())
        .map(|t| format!(" \"{}\"", t.replace('"', "\\\"")))
        .unwrap_or_default()
}
