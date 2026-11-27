//! Typed Tier-1 patch model ([`TypedRsxPatch`]) and its faithful lowering to today's
//! `HotPatchMsg::TemplatePatch` wire form (CSS attribute strings applied through
//! `nve_components::css` by both the native and the web consumer).

use std::cell::RefCell;
use std::fmt;

use nve_components::{CssAttrResult, STYLE_LAYER_ALL, apply_css_attr_layers_status_to_tx};
use nve_engine::HotPatchMsg;
use nve_store::{ChangeSet, NodeId, NodeStore};

use super::attrs::{AttrSpec, NumberRule};
use super::eval::TypedAttrValue;

/// The `dioxus-rsx` template a node is written in: the `rsx!` call site (`line!()` /
/// `column!()` of the built source) and the template's DFS index within that call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateCoord {
    pub line: u32,
    pub column: u32,
    pub index: u32,
}

/// Where a typed change applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateTarget {
    pub template: TemplateCoord,
    /// Child-index path from the template roots.
    pub node_path: Vec<usize>,
    /// Static `test_id` of the element (attributes) or of the nearest native ancestor (text).
    pub test_id: Option<String>,
    /// No other element in the file carries the same static `test_id`.
    pub(super) test_id_unique: bool,
    /// Baseline token index of the element's `{` (attributes) or the text literal.
    pub(super) anchor_tok: u32,
}

impl TemplateTarget {
    /// The static `test_id` the string patch path can address without ambiguity.
    fn legacy_target(&self, what: &str) -> Result<&str, String> {
        match self.test_id.as_deref() {
            Some(id) if self.test_id_unique => Ok(id),
            Some(id) => Err(format!(
                "{what} under duplicated `test_id` {id:?} cannot be targeted uniquely"
            )),
            None => Err(format!(
                "{what} without a static `test_id` owner cannot be targeted until template \
                 identity lands (typed RowPatch lowering)"
            )),
        }
    }
}

/// One element's target, its `test_id` and its `(attribute, css)` updates.
type ElementUpdates<'a> = (&'a TemplateTarget, &'a str, Vec<(String, String)>);

/// One changed native-element style attribute value.
#[derive(Debug, Clone, PartialEq)]
pub struct TypedAttrChange {
    pub target: TemplateTarget,
    pub attr: &'static AttrSpec,
    pub old: TypedAttrValue,
    pub new: TypedAttrValue,
}

/// One changed static text child.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextChange {
    pub target: TemplateTarget,
    pub old: String,
    pub new: String,
    /// `old` occurs once among the static texts inside the owner element.
    pub(super) unique_in_owner: bool,
}

/// Every typed change of one Tier-1 save, in source order, ready for `RowPatch` lowering.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypedRsxPatch {
    pub attr_changes: Vec<TypedAttrChange>,
    pub text_changes: Vec<TextChange>,
}

impl TypedRsxPatch {
    pub fn is_empty(&self) -> bool {
        self.attr_changes.is_empty() && self.text_changes.is_empty()
    }

    /// Lowers to `TemplatePatch` messages: one per changed text node (exact old -> new text in
    /// its owner's subtree), then one per changed element. Fails (Tier-2) for anything the
    /// string path cannot apply faithfully: targets without a unique static `test_id`, old text
    /// that is not unique in its owner, values the CSS parser rejects, and `style` edits that
    /// drop declarations (the consumers merge, they do not clear).
    pub fn to_template_patches(
        &self,
        template_id: &str,
        generation: u64,
    ) -> Result<Vec<HotPatchMsg>, String> {
        let message =
            |target: &TemplateTarget, test_id: &str, attrs, texts| HotPatchMsg::TemplatePatch {
                generation,
                template_id: template_id.to_owned(),
                attr_updates: attrs,
                text_updates: Vec::new(),
                target_test_id: Some(test_id.to_owned()),
                node_path: target.node_path.clone(),
                text_replacements: texts,
            };
        let mut messages = Vec::with_capacity(self.text_changes.len() + self.attr_changes.len());
        for change in &self.text_changes {
            let what = format!("text {:?}", change.old);
            let test_id = change.target.legacy_target(&what)?;
            if !change.unique_in_owner {
                return Err(format!(
                    "{what} occurs more than once under `test_id` {test_id:?}"
                ));
            }
            let texts = vec![(change.old.clone(), change.new.clone())];
            messages.push(message(&change.target, test_id, Vec::new(), texts));
        }

        // Group attribute changes per element, keeping first-appearance order.
        let mut elements: Vec<ElementUpdates<'_>> = Vec::new();
        for change in &self.attr_changes {
            let name = change.attr.name;
            let test_id = change.target.legacy_target(&format!("`{name}` edit"))?;
            let update = (
                name.to_owned(),
                css_value(&change.old, &change.new, change.attr)?,
            );
            match elements
                .iter_mut()
                .find(|(t, ..)| t.anchor_tok == change.target.anchor_tok)
            {
                Some((.., updates)) => updates.push(update),
                None => elements.push((&change.target, test_id, vec![update])),
            }
        }
        messages.extend(
            elements
                .into_iter()
                .map(|(target, test_id, updates)| message(target, test_id, updates, Vec::new())),
        );
        Ok(messages)
    }
}

impl fmt::Display for TemplateTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TemplateCoord {
            line,
            column,
            index,
        } = self.template;
        write!(f, "rsx!@{line}:{column}#{index} path {:?}", self.node_path)?;
        match &self.test_id {
            Some(id) => write!(f, " test_id {id:?}"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for TypedAttrChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.attr.name;
        write!(f, "{name}: {} -> {} ({})", self.old, self.new, self.target)
    }
}

impl fmt::Display for TextChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "text: {:?} -> {:?} ({})",
            self.old, self.new, self.target
        )
    }
}

/// CSS text of `new` for attribute `spec` such that `nve_components::css` stores exactly what
/// the compiled app stores for the same RSX value. Numbers mirror the typed path
/// (`apply_numeric_attr` / `apply_int_attr`: `f32` conversion and clamps).
pub fn css_value(
    old: &TypedAttrValue,
    new: &TypedAttrValue,
    spec: &AttrSpec,
) -> Result<String, String> {
    let name = spec.name;
    match (new, spec.number) {
        (TypedAttrValue::String(s), _) if name == "style" => {
            if let TypedAttrValue::String(old) = old
                && let Some(key) = style_keys(old).find(|k| !style_keys(s).any(|n| n == *k))
            {
                return Err(format!(
                    "`style` edit drops `{key}`; patch consumers merge declarations (Tier-2)"
                ));
            }
            Ok(s.clone())
        }
        (TypedAttrValue::String(s), _) if css_applies(name, s) => Ok(s.clone()),
        (TypedAttrValue::String(s), _) => Err(format!("`{name}: {s:?}` is not valid CSS for nve")),
        (TypedAttrValue::Int(v), Some(NumberRule::ZIndex)) => {
            Ok((*v).clamp(i32::MIN.into(), i32::MAX.into()).to_string())
        }
        (TypedAttrValue::Int(v), Some(rule)) => Ok(css_float(rule, *v as f64)),
        (TypedAttrValue::Float(v), Some(rule)) => Ok(css_float(rule, *v)),
        (TypedAttrValue::Int(_) | TypedAttrValue::Float(_), None) => Err(format!(
            "`{name}` ignores number literals on the typed path"
        )),
    }
}

/// A number as the typed path stores it (`v as f32`, non-finite as `0`, then clamped). Rust's
/// shortest round-trip formatting re-parses to the same `f32`.
fn css_float(rule: NumberRule, v: f64) -> String {
    let f = if v.is_finite() { v as f32 } else { 0.0 };
    match rule {
        NumberRule::Px { min } => format!("{}px", f.max(min)),
        NumberRule::Unitless { min, max } => f.clamp(min, max).to_string(),
        NumberRule::ZIndex => (f as i32).to_string(),
    }
}

/// Property names declared by an inline `style` string.
fn style_keys(style: &str) -> impl Iterator<Item = &str> {
    style.split(';').filter_map(|decl| {
        let (key, value) = decl.split_once(':')?;
        (!key.trim().is_empty() && !value.trim().is_empty()).then(|| key.trim())
    })
}

/// Whether `nve_components::css` applies `name: value` (an invalid value would make the native
/// writer drop the attribute while the web store write keeps the old value). Parses into one
/// reused scratch node; the transaction is never committed.
fn css_applies(name: &str, value: &str) -> bool {
    thread_local! {
        static SCRATCH: RefCell<Option<(NodeStore, NodeId)>> = const { RefCell::new(None) };
    }
    SCRATCH.with_borrow_mut(|scratch| {
        let (store, id) = scratch.get_or_insert_with(|| {
            let mut store = NodeStore::new();
            let mut tx = store.tx();
            let id = tx.create();
            tx.append_child(NodeId::ROOT, id);
            let mut changes = ChangeSet::default();
            tx.commit_into(&mut changes);
            (store, id)
        });
        let mut tx = store.tx();
        matches!(
            apply_css_attr_layers_status_to_tx(&mut tx, *id, name, value, STYLE_LAYER_ALL),
            CssAttrResult::Applied(_)
        )
    })
}
