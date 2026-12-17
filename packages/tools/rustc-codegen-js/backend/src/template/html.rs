//! The template's HTML as a tree of nodes, parsed once at compile time.

use super::*;

/// What kind of node a walk reached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NodeKind {
    Element,
    Text,
    /// A `<!>` anchor, or any comment that is not one of the two markers below.
    Comment,
    /// The `<!$>` opening a hydratable marker pair.
    MarkerOpen,
    /// The `<!/>` closing one.
    MarkerClose,
}

impl NodeKind {
    /// Whether the node is a comment of any of the three forms, which is what makes a child hole
    /// *anchored*: the value goes before the comment rather than into the node the walk reached.
    pub(crate) fn is_comment(self) -> bool {
        matches!(self, NodeKind::Comment | NodeKind::MarkerOpen | NodeKind::MarkerClose)
    }
}

/// One node of a parsed template.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Node {
    pub(super) kind: NodeKind,
    pub(super) children: Vec<Node>,
}

/// The node tree of one template's HTML.
///
/// The grammar is the closed one the `view!` emitter writes: elements with attributes, text runs,
/// and the three comment forms. It is not an HTML parser and does not try to be one; a construct
/// outside that grammar makes a walk unresolvable, which is reported at the call site rather than
/// guessed at.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Tree {
    pub(super) roots: Vec<Node>,
}

/// The elements an HTML parser closes without a closing tag.
pub(super) const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

impl Tree {
    /// Parses `html` into the tree a browser's fragment parser would build from it.
    pub(super) fn parse(html: &str) -> Tree {
        let bytes = html.as_bytes();
        let mut at = 0;
        // A stack of the open elements' child lists; the bottom one is the roots.
        let mut stack: Vec<(String, Vec<Node>)> = vec![(String::new(), Vec::new())];

        while at < bytes.len() {
            if bytes[at] != b'<' {
                let end = match html[at..].find('<') {
                    Some(offset) => at + offset,
                    None => bytes.len(),
                };
                push(&mut stack, Node { kind: NodeKind::Text, children: Vec::new() });
                at = end;
                continue;
            }

            // A comment: `<!>`, `<!$>`, `<!/>`, or a full `<!-- .. -->`. The two markers are told
            // apart from an anchor because a hydratable walk re-bases on the closing one; see
            // [`Walk::plan`].
            if html[at..].starts_with("<!") {
                let end = match html[at..].starts_with("<!--") {
                    true => html[at..].find("-->").map(|offset| at + offset + 3),
                    false => html[at..].find('>').map(|offset| at + offset + 1),
                };
                let kind = match &html[at..end.unwrap_or(bytes.len())] {
                    "<!$>" => NodeKind::MarkerOpen,
                    "<!/>" => NodeKind::MarkerClose,
                    _ => NodeKind::Comment,
                };
                push(&mut stack, Node { kind, children: Vec::new() });
                at = end.unwrap_or(bytes.len());
                continue;
            }

            // A closing tag: pop back to the matching open element, if there is one.
            if html[at..].starts_with("</") {
                let end = html[at..].find('>').map(|offset| at + offset + 1);
                let name = tag_name(&html[at + 2..]);
                if let Some(depth) = stack.iter().rposition(|(open, _)| *open == name) {
                    while stack.len() > depth {
                        close(&mut stack);
                    }
                }
                at = end.unwrap_or(bytes.len());
                continue;
            }

            // An opening tag. Attribute values may hold `>`, so the scan honours quoting.
            let name = tag_name(&html[at + 1..]);
            let end = tag_end(html, at);
            let self_closing = html[at..end].trim_end_matches('>').trim_end().ends_with('/');
            if VOID_ELEMENTS.contains(&name.as_str()) || self_closing {
                push(&mut stack, Node { kind: NodeKind::Element, children: Vec::new() });
            } else {
                stack.push((name, Vec::new()));
            }
            at = end;
        }

        while stack.len() > 1 {
            close(&mut stack);
        }
        Tree { roots: stack.pop().map(|(_, roots)| roots).unwrap_or_default() }
    }

    /// The same tree with the synthetic `<svg>` wrapper stripped: the wrapper's children become the
    /// roots.
    ///
    /// This is the parse-side half of the pair CONTRACT-DOM 2.2 describes. The runtime unwraps one
    /// extra level for an SVG template, so the node a walk starts from is the wrapper's first child
    /// and not the wrapper. A tree left rooted at the wrapper answers every `kind_at` one level too
    /// high, which turns a sole-child insert into an anchored one and back, with no diagnostic.
    pub(super) fn inside_svg_wrapper(self) -> Tree {
        match self.roots.into_iter().next() {
            Some(wrapper) => Tree { roots: wrapper.children },
            None => Tree { roots: Vec::new() },
        }
    }

    /// The kind of the node `path` reaches from the template root, if it reaches one.
    ///
    /// The root of the walk is the template's own root node, which is the first of `roots`: a
    /// template with several roots is instantiated one root at a time, and each carries its own
    /// walk.
    pub(crate) fn kind_at(&self, path: &[Step]) -> Option<NodeKind> {
        self.node_at(path).map(|node| node.kind)
    }

    pub(super) fn node_at(&self, path: &[Step]) -> Option<&Node> {
        let mut node = self.roots.first()?;
        // `siblings` is the list `node` lives in, which is what a `nextSibling` step moves along.
        let mut siblings: &[Node] = &self.roots;
        let mut index = 0usize;
        for step in path {
            match step {
                Step::FirstChild => {
                    siblings = &node.children;
                    index = 0;
                    node = siblings.first()?;
                }
                Step::NextSibling => {
                    index += 1;
                    node = siblings.get(index)?;
                }
            }
        }
        Some(node)
    }
}

/// Appends a node to the innermost open element.
pub(super) fn push(stack: &mut [(String, Vec<Node>)], node: Node) {
    if let Some((_, children)) = stack.last_mut() {
        children.push(node);
    }
}

/// Closes the innermost open element, appending it to its parent.
pub(super) fn close(stack: &mut Vec<(String, Vec<Node>)>) {
    let Some((_, children)) = stack.pop() else { return };
    push(stack, Node { kind: NodeKind::Element, children });
}

/// The tag name at the start of `rest`, lowercased.
pub(super) fn tag_name(rest: &str) -> String {
    rest.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == ':')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The byte just past the `>` closing the tag that starts at `at`.
pub(super) fn tag_end(html: &str, at: usize) -> usize {
    let bytes = html.as_bytes();
    let mut quote = None;
    let mut index = at;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return index + 1,
            None => {}
        }
        index += 1;
    }
    bytes.len()
}

// -------------------------------------------------------------------------------------------
// The walk
// -------------------------------------------------------------------------------------------
