//! Append-only speech transcript from the engine's exposed semantic tree.
use std::collections::HashMap;
use std::fmt::Write;

use nativeview_abi::NodeId;
use nativeview_engine::semantics::{SemanticScratch, SemanticStyleOracle, resolve_node_role};
use nativeview_engine::semantics_query::SemanticTree;
use nativeview_store::{MAX_TREE_DEPTH, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaLive, AriaRole, AriaTriState, TextContent};

/// How an interactive session chooses its output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreenReaderMode {
    /// Follow NV_TUI_SCREEN_READER, then TERM.
    #[default]
    Auto,
    /// Always append semantic lines.
    Linear,
    /// Always render the cell grid.
    Grid,
}

impl ScreenReaderMode {
    /// Explicit application preferences take precedence over the environment.
    pub fn resolve(self, setting: Option<&str>, term: Option<&str>) -> bool {
        match self {
            Self::Linear => true,
            Self::Grid => false,
            Self::Auto => match setting {
                Some("1") => true,
                Some("0") => false,
                _ => term == Some("dumb"),
            },
        }
    }

    /// Resolve against this terminal.
    pub fn enabled(self) -> bool {
        self.resolve(
            std::env::var("NV_TUI_SCREEN_READER").ok().as_deref(),
            std::env::var("TERM").ok().as_deref(),
        )
    }
}

/// Keeps only the last exposed lines. Removed nodes are announced again on re-entry.
#[derive(Default)]
pub struct LinearReader {
    traversal: SemanticScratch,
    line: String,
    last: HashMap<NodeId, (String, bool)>,
    focus: Option<NodeId>,
}

fn append(line: &mut String, text: &str) {
    let mut space = !line.is_empty();
    for c in text.chars() {
        if c.is_whitespace() {
            space = !line.is_empty();
        } else if !c.is_control() {
            if space {
                line.push(' ');
            }
            space = false;
            line.push(c);
        }
    }
}

fn context(store: &NodeStore, id: NodeId) -> (bool, Option<AriaLive>) {
    let mut current = Some(id);
    let mut live = None;
    let mut consumed = false;
    for _ in 0..MAX_TREE_DEPTH {
        let Some(node) = current else { break };
        let role = resolve_node_role(store, node);
        consumed |= node != id && role.supports_name_from_content();
        if live.is_none() {
            live = store
                .try_row::<Accessibility>(node)
                .and_then(|a| a.live())
                .or(match role.aria {
                    Some(AriaRole::Alert) => Some(AriaLive::Assertive),
                    Some(AriaRole::Status) => Some(AriaLive::Polite),
                    _ => None,
                });
        }
        current = store.parent(node).filter(|p| *p != node);
    }
    (consumed, live)
}

impl LinearReader {
    /// Append changed lines in document order, even when they lie beyond the viewport.
    /// CRLF advances raw terminals to column zero without cursor control sequences.
    pub fn render<O: SemanticStyleOracle>(
        &mut self,
        store: &NodeStore,
        oracle: O,
        focus: Option<NodeId>,
        out: &mut Vec<u8>,
    ) {
        let mut visible_focus = None;
        SemanticTree::with_oracle(store, oracle).visit_accessible(
            &mut self.traversal,
            |id, disabled, name| {
                let role = resolve_node_role(store, id).aria;
                let a = store.try_row::<Accessibility>(id);
                let text = store.try_row::<TextContent>(id);
                if role.is_none() && a.is_none() && text.is_none() {
                    return;
                }
                let focused = focus == Some(id);
                let (consumed, live) = context(store, id);
                let plain = matches!(role, None | Some(AriaRole::Text | AriaRole::Presentation));
                if plain && consumed && !focused {
                    return;
                }
                let name = if name.is_empty() {
                    text.map_or("", |t| t.text())
                } else {
                    name
                };
                let value = a.map_or("", |row| row.value_text());
                if name.is_empty()
                    && value.trim().is_empty()
                    && !focused
                    && (plain || matches!(role, Some(AriaRole::Status | AriaRole::Alert)))
                {
                    return;
                }
                let line = &mut self.line;
                line.clear();
                match live {
                    Some(AriaLive::Assertive) => append(line, "alert"),
                    Some(AriaLive::Polite) => append(line, "live"),
                    _ => {}
                }
                if let Some(role) = role
                    && !plain
                    && !(role == AriaRole::Alert && live == Some(AriaLive::Assertive))
                {
                    append(line, role.as_aria_str());
                    if role == AriaRole::Heading
                        && let Some(level) = a.and_then(|a| a.level())
                    {
                        let _ = write!(line, " {level}");
                    }
                }
                append(line, name);
                if let Some(a) = a {
                    if value != name {
                        append(line, value);
                    }
                    for (state, yes, no, mixed) in [
                        (a.checked(), "checked", "unchecked", "mixed"),
                        (a.selected(), "selected", "", "partially selected"),
                        (a.expanded(), "expanded", "collapsed", "partially expanded"),
                        (a.pressed(), "pressed", "not pressed", "partially pressed"),
                    ] {
                        match state {
                            Some(AriaTriState::True) => append(line, yes),
                            Some(AriaTriState::False) => append(line, no),
                            Some(AriaTriState::Mixed) => append(line, mixed),
                            None => {}
                        }
                    }
                }
                if disabled {
                    append(line, "disabled");
                }
                if line.is_empty() {
                    return;
                }
                if focused {
                    visible_focus = Some(id);
                }
                let (previous, seen) = self.last.entry(id).or_default();
                *seen = true;
                if previous != line || (focused && self.focus != focus) {
                    if focused {
                        out.extend_from_slice(b"focus ");
                    }
                    out.extend_from_slice(line.as_bytes());
                    out.extend_from_slice(b"\r\n");
                    std::mem::swap(previous, line);
                }
            },
        );
        self.last.retain(|_, (_, seen)| std::mem::take(seen));
        self.focus = visible_focus;
    }
}
