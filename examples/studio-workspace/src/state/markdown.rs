//! GitHub-Flavored Markdown codec for [`WorkspaceDoc`]: block export
//! ([`WorkspaceDoc::to_markdown`]), block import ([`parse_markdown_blocks`]), and the in-place
//! source edit action ([`WorkspaceState::apply_active_doc_markdown`]).

use super::WorkspaceState;
use super::docs::{DocBlock, DocBlockKind, WorkspaceDoc};

impl WorkspaceDoc {
    /// Exports this document to clean GitHub-Flavored Markdown.
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(self.blocks.len() * 64 + 64);
        let has_leading_h1 = self
            .blocks
            .first()
            .is_some_and(|b| matches!(b.kind, DocBlockKind::Heading1));
        if !has_leading_h1 && !self.title.is_empty() {
            out.push_str("# ");
            out.push_str(&self.title);
            if !self.blocks.is_empty() {
                out.push_str("\n\n");
            }
        }
        for (idx, block) in self.blocks.iter().enumerate() {
            if idx > 0 {
                let joined_checklist =
                    self.blocks[idx - 1].kind.is_checklist() && block.kind.is_checklist();
                out.push_str(if joined_checklist { "\n" } else { "\n\n" });
            }
            match block.kind {
                DocBlockKind::Heading1 => out.push_str("# "),
                DocBlockKind::Heading2 => out.push_str("## "),
                DocBlockKind::Paragraph => {}
                DocBlockKind::Checklist { checked: true } => out.push_str("- [x] "),
                DocBlockKind::Checklist { checked: false } => out.push_str("- [ ] "),
                DocBlockKind::Code => out.push_str("```\n"),
                DocBlockKind::Callout => out.push_str("> "),
            }
            out.push_str(&block.text);
            if block.kind == DocBlockKind::Code {
                out.push_str("\n```");
            }
        }
        out
    }
}

/// Parses GitHub-Flavored Markdown into `(optional_h1_title, blocks)`: `#` → `H1` (the first one
/// is the title), `##`–`####` → `H2`, `- [ ]` / `- [x]` → checklist, fenced code → `Code`, `>` →
/// `Callout`, and blank-line separated text → `Paragraph`. Inverse of [`WorkspaceDoc::to_markdown`].
pub fn parse_markdown_blocks(markdown: &str) -> (Option<String>, Vec<(DocBlockKind, String)>) {
    let (mut title, mut blocks) = (None, Vec::new());
    let (mut para, mut code, mut in_code) = (String::new(), String::new(), false);
    let flush = |buf: &mut String, out: &mut Vec<(DocBlockKind, String)>| {
        if !buf.trim().is_empty() {
            out.push((DocBlockKind::Paragraph, buf.trim().to_owned()));
        }
        buf.clear();
    };
    for raw in markdown.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let t = line.trim();
        if t.starts_with("```") {
            flush(&mut para, &mut blocks);
            if in_code {
                blocks.push((DocBlockKind::Code, code.trim_end().to_owned()));
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            if !code.is_empty() {
                code.push('\n');
            }
            code.push_str(line);
            continue;
        }
        if t.is_empty() {
            flush(&mut para, &mut blocks);
        } else if let Some(h1) = t.strip_prefix("# ").map(str::trim).filter(|s| !s.is_empty()) {
            flush(&mut para, &mut blocks);
            title.get_or_insert_with(|| h1.to_owned());
            blocks.push((DocBlockKind::Heading1, h1.to_owned()));
        } else if t.starts_with("## ") || t.starts_with("### ") || t.starts_with("#### ") {
            flush(&mut para, &mut blocks);
            let txt = t.trim_start_matches('#').trim();
            if !txt.is_empty() {
                blocks.push((DocBlockKind::Heading2, txt.to_owned()));
            }
        } else if let Some(r) = ["- [x] ", "- [X] ", "* [x] ", "* [X] "]
            .iter()
            .find_map(|p| t.strip_prefix(p))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            flush(&mut para, &mut blocks);
            blocks.push((DocBlockKind::Checklist { checked: true }, r.to_owned()));
        } else if let Some(r) = ["- [ ] ", "* [ ] "]
            .iter()
            .find_map(|p| t.strip_prefix(p))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            flush(&mut para, &mut blocks);
            blocks.push((DocBlockKind::Checklist { checked: false }, r.to_owned()));
        } else if let Some(r) = t.strip_prefix('>').map(str::trim).filter(|s| !s.is_empty()) {
            flush(&mut para, &mut blocks);
            blocks.push((DocBlockKind::Callout, r.to_owned()));
        } else {
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(t);
        }
    }
    if in_code && !code.trim().is_empty() {
        blocks.push((DocBlockKind::Code, code.trim_end().to_owned()));
    }
    flush(&mut para, &mut blocks);
    (title, blocks)
}

impl WorkspaceState {
    /// Replaces the active document's blocks with `markdown` parsed by [`parse_markdown_blocks`]
    /// as one undoable action. Existing block ids are reused positionally (stable keyed rows), a
    /// leading `# H1` renames the document, and an open inline block edit is cancelled.
    ///
    /// Returns the new block count, or `None` (no history entry) when there is no active
    /// document, the source holds no blocks, or the parsed blocks equal the current ones.
    pub fn apply_active_doc_markdown(&mut self, markdown: &str) -> Option<usize> {
        let (_, parsed) = parse_markdown_blocks(markdown);
        let doc = self.active_doc()?;
        let unchanged = parsed.len() == doc.blocks.len()
            && parsed
                .iter()
                .zip(&doc.blocks)
                .all(|((kind, text), b)| *kind == b.kind && *text == b.text);
        if parsed.is_empty() || unchanged {
            return None;
        }
        let doc_id = doc.id;
        let mut next_bid = self.current.next_block_id;
        let blocks: Vec<DocBlock> = parsed
            .into_iter()
            .enumerate()
            .map(|(idx, (kind, text))| {
                let id = doc.blocks.get(idx).map_or_else(
                    || {
                        let fresh = next_bid;
                        next_bid = next_bid.saturating_add(1);
                        fresh
                    },
                    |b| b.id,
                );
                DocBlock { id, kind, text }
            })
            .collect();
        let count = blocks.len();
        let title = match blocks.first() {
            Some(DocBlock { kind: DocBlockKind::Heading1, text, .. }) => text.clone(),
            _ => doc.title.clone(),
        };
        self.commit_action(format!("Apply Markdown -> {title}"), |s| {
            if let Some(doc) = s.docs.make_mut().iter_mut().find(|d| d.id == doc_id) {
                doc.blocks = blocks;
                doc.title = title;
            }
            s.next_block_id = next_bid;
            s.doc_editing_block_id = None;
            s.doc_edit_draft.clear();
        });
        self.last_clipboard_notice = Some(format!("Applied Markdown ({count} blocks)"));
        Some(count)
    }
}
