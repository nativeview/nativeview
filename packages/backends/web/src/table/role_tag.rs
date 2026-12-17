//! Semantic HTML tags of core `Accessibility` roles (`button`, `h1`-`h6`, landmarks, `ul` / `ol`
//! / `li`, `code`, `pre`). A plugin's tag wins over these, and nodes without one of these roles
//! fall back to `span` / `div` in [`super::WebTableRegistry::resolve_tag`].

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole};

/// The tag `node`'s role maps to, if any.
pub(crate) fn core_role_tag(store: &NodeStore, node: NodeId) -> Option<&'static str> {
    let a11y = store.try_row::<Accessibility>(node)?;
    Some(match a11y.role()? {
        AriaRole::Button => "button",
        AriaRole::Heading => match a11y.level() {
            Some(1) => "h1",
            Some(3) => "h3",
            Some(4) => "h4",
            Some(5) => "h5",
            Some(6) => "h6",
            _ => "h2",
        },
        AriaRole::List if a11y.ordered() => "ol",
        AriaRole::List => "ul",
        AriaRole::ListItem => "li",
        AriaRole::Navigation => "nav",
        AriaRole::Main => "main",
        AriaRole::Article => "article",
        AriaRole::Complementary => "aside",
        AriaRole::Banner => "header",
        AriaRole::ContentInfo => "footer",
        AriaRole::Form => "form",
        // No `<dialog>` for a role alone: only an `HtmlSemantics` overlay (a plugin tag) gets
        // `show()` / `showModal()`, so a role-only `<dialog>` would stay closed and hidden
        // forever. `role="dialog"` on the `div` keeps the semantics.
        AriaRole::Code => "code",
        AriaRole::CodeBlock => "pre",
        _ => return None,
    })
}
