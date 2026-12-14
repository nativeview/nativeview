//! Attribute-only classes shared by the inline fragment writer and the stylesheet renderer.

use nativeview_abi::hash::HashSet;
use nativeview_store::{NodeId, NodeStore};

use super::{CssClassNaming, state::group_class_with};
use crate::WebTableRegistry;

impl WebTableRegistry {
    pub(crate) fn append_class_tokens(
        &self,
        store: &NodeStore,
        id: NodeId,
        active: u128,
        out: &mut String,
    ) {
        let mask = active & self.class_tokens_mask();
        if mask == 0 {
            return;
        }
        self.for_each_in_mask(mask, |sys| append_tokens(out, sys.class_tokens(store, id)));
    }
}

// Short lists need no scratch storage. Seventeen nonempty tokens require at least
// 33 bytes with separators, so ordinary small inputs avoid a second scan.
pub(crate) fn many_tokens(list: &str) -> bool {
    const LINEAR_LIMIT: usize = 16;
    list.len() > 2 * LINEAR_LIMIT && list.split_ascii_whitespace().nth(LINEAR_LIMIT).is_some()
}

// NUL cannot round-trip through the HTML parser. Renderer-owned markers and
// generated names have the same meaning in fragments and in both naming modes.
fn app_token(token: &str) -> bool {
    !token.contains('\0')
        && token != "nv"
        && !token.starts_with("nv-")
        && token != group_class_with(CssClassNaming::Compact)
        && CssClassNaming::infer_from_class(token).is_none()
}

fn append_tokens(out: &mut String, list: &str) {
    if list.is_empty() {
        return;
    }
    let tokens = list.split_ascii_whitespace().filter(|t| app_token(t));
    if many_tokens(list) {
        // Borrow both inputs while building the union in first-seen order.
        let prefix = std::mem::take(out);
        let mut seen: HashSet<_> = prefix.split_ascii_whitespace().collect();
        out.reserve(prefix.len() + list.len() + 1);
        out.push_str(&prefix);
        for token in tokens {
            if seen.insert(token) {
                append(out, token);
            }
        }
    } else {
        for token in tokens {
            if !out.split(' ').any(|old| old == token) {
                append(out, token);
            }
        }
    }
}

pub(super) fn append(out: &mut String, token: &str) {
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(token);
}
