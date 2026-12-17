//! Walking to a hole: the DOM navigation path from a template's root to each node it fills.

use super::*;

/// The walks one instantiation needs, lowered to temporaries that share their prefixes.
///
/// Every prefix of every needed walk gets a name, which is both what shares the work between two
/// holes under one element and what CONTRACT-DOM 3.2 describes: only nodes on the path to a
/// dynamic position are named at all.
///
/// # Re-basing a hydratable walk
///
/// A template's paths describe the *client* tree, where a dynamic child is an empty `<!$><!/>`
/// pair. The nodes a hydratable walk moves over are the *server's*, and there the pair has the
/// rendered value between its two markers. So `<!$>.nextSibling` is the first node of that value
/// rather than the `<!/>`, and every step taken after the pair would land somewhere the client
/// tree does not describe.
///
/// `_$getNextMarker` is what bridges the two: given the node after the `<!$>` it scans forward to
/// the matching `<!/>` and returns it together with the nodes it passed. So the closing marker is
/// named by that call rather than by a `nextSibling`, and the walk continues from there. This is
/// the shape the reference compiler emits, and the reason the call belongs to the walk rather than
/// to the hole that also uses its result.
pub(crate) struct Walk {
    /// `(path, expression)` for every named node, shortest path first, root included.
    pub(super) nodes: Vec<(Vec<Step>, Expr)>,
    /// `(path of the `<!$>`, the `[closing marker, nodes between]` pair naming it)`.
    pub(super) pairs: Vec<(Vec<Step>, Expr)>,
}

impl Walk {
    /// Plans the walks reaching every path in `paths`, rooted at `root`.
    ///
    /// `bind` is asked for a name for each step past the root, in the order the statements must
    /// run; it is [`crate::base::FnCx::temp`] at a call site and a plain counter in a test.
    /// `marker_pair` is handed the node after a `<!$>` and answers with the name of the
    /// `_$getNextMarker` pair for it; a walk over a template with no marker pair never calls it.
    ///
    /// `tree` is the template's own node tree, which is what says where those pairs are.
    pub(crate) fn plan(
        root: Expr,
        tree: &Tree,
        paths: &[&[Step]],
        mut bind: impl FnMut(Expr) -> Expr,
        mut marker_pair: impl FnMut(Expr) -> Expr,
    ) -> Walk {
        // Every prefix, so that a walk is one step past a node that already has a name.
        let mut wanted: Vec<Vec<Step>> = Vec::new();
        for path in paths {
            for length in 1..=path.len() {
                let prefix = path[..length].to_vec();
                if !wanted.contains(&prefix) {
                    wanted.push(prefix);
                }
            }
        }
        // Shortest first, so a prefix is always named before what extends it. Ties keep discovery
        // order, which is the order the holes are written in.
        wanted.sort_by_key(Vec::len);

        let mut nodes: Vec<(Vec<Step>, Expr)> = vec![(Vec::new(), root)];
        let mut pairs: Vec<(Vec<Step>, Expr)> = Vec::new();
        for path in wanted {
            let (parent, step) = path.split_at(path.len() - 1);
            let base = nodes
                .iter()
                .find(|(known, _)| known == parent)
                .map(|(_, expr)| expr.clone())
                .expect("a prefix is planned before what extends it");
            // The closing marker of a pair is what `_$getNextMarker` returns, not a sibling of the
            // opening one: on the server there is rendered content in between.
            let closes_a_pair = step[0] == Step::NextSibling
                && tree.kind_at(&path) == Some(NodeKind::MarkerClose)
                && tree.kind_at(parent) == Some(NodeKind::MarkerOpen);
            if closes_a_pair {
                let pair = marker_pair(jsast::member(base, Step::NextSibling.property()));
                pairs.push((parent.to_vec(), pair.clone()));
                nodes.push((path, jsast::index(pair, jsast::num(0))));
                continue;
            }
            let expr = bind(jsast::member(base, step[0].property()));
            nodes.push((path, expr));
        }
        Walk { nodes, pairs }
    }

    /// The expression naming the node `path` reaches.
    pub(crate) fn at(&self, path: &[Step]) -> Option<Expr> {
        self.nodes
            .iter()
            .find(|(known, _)| known.as_slice() == path)
            .map(|(_, expr)| expr.clone())
    }

    /// The `_$getNextMarker` pair of the `<!$>` at `path`: `[closing marker, nodes between]`.
    ///
    /// `_$insert` takes both, which is what lets a hydrating insert adopt the nodes the server
    /// wrote instead of replacing them.
    pub(crate) fn marker_pair(&self, path: &[Step]) -> Option<Expr> {
        self.pairs
            .iter()
            .find(|(known, _)| known.as_slice() == path)
            .map(|(_, expr)| expr.clone())
    }

    /// How many nodes the walk names, the root included.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.nodes.len()
    }
}

/// The `delegateEvents` names of a set of templates, deduplicated and ordered.
pub(crate) fn delegated_events<'a>(templates: impl Iterator<Item = &'a Template>) -> Vec<String> {
    let mut events: Vec<String> = Vec::new();
    for template in templates {
        for event in &template.events {
            if !events.iter().any(|known| known == event) {
                events.push(event.clone());
            }
        }
    }
    events.sort();
    events
}

/// Renders a walk as the property chain it reads, for a diagnostic.
pub(crate) fn render_path(path: &[Step]) -> String {
    let mut out = String::from("root");
    for step in path {
        let _ = write!(out, ".{}", step.property());
    }
    out
}
