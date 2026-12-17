//! `view!` templates: the payload `view-abi` hands over, and the dom-expressions calls it becomes.
//!
//! A view compiled for the client reaches the backend as marker calls (see [`crate::abi`]) whose
//! first argument is a `static view_abi::TemplateData`. This module owns the three steps that turn
//! one of those into JavaScript:
//!
//! 1. [`Template::read`] decodes the static with [`crate::constant::read`], checking [`ABI_VERSION`].
//! 2. [`Template::tree`] rebuilds the node tree the template's HTML describes, which is what says
//!    whether a hole's walk lands on an anchor comment or on the element itself.
//! 3. [`crate::base::FnCx::instantiate_template`] emits the cloner, the walk, and the holes.
//!
//! # Why the HTML is parsed
//!
//! A [`HoleKind::Child`] hole's walk reaches one of two things, and the emitted call differs: the
//! element the value is the sole child of (`_$insert(el, value)`), or an anchor comment before
//! which it goes (`_$insert(parent, value, anchor)`). The two are indistinguishable from the walk
//! alone — `c` is both "the first child element" and "the first child, which is an anchor" — so
//! the node it reaches has to be looked at. [`Tree`] is the smallest parser that answers it, over
//! the closed grammar the emitter writes rather than over HTML in general.
//!
//! # Memo hoisting
//!
//! A conditional's test is hoisted into `_$memo` (CONTRACT-DOM 6.4), which needs the test as a
//! value of its own rather than buried in a closure that also builds the branches. `view_abi::cond`
//! is what hands it over, and [`crate::abi::FnCx::codegen_cond`] is what emits the memo. A `match`,
//! and an `if` whose test binds, still arrive as one closure and get no memo; see that ABI marker
//! for why.

use std::fmt::Write as _;

use rustc_hir::def_id::DefId;
use rustc_middle::ty::TyCtxt;

use crate::cgu::CguCx;
use crate::constant::read::{self, ConstVal};
use crate::item::{ItemKind, JsItem, JsName, Linkage, SourceOrder};
use crate::jsast::{self, Expr};

mod html;
mod walk;
#[cfg(test)]
mod tests;

pub(crate) use html::*;
pub(crate) use walk::*;

/// The `view_abi::ABI_VERSION` this backend decodes. A payload announcing anything else is refused
/// by name rather than read as if it had this shape.
pub(crate) const ABI_VERSION: u32 = 6;

/// `view_abi::NO_EFFECT_GROUP`: the group of a hole no shared effect drives.
const NO_EFFECT_GROUP: u32 = u32::MAX;

/// One step of a hole's walk from the template root.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Step {
    FirstChild,
    NextSibling,
}

impl Step {
    /// The DOM property this step reads.
    fn property(self) -> &'static str {
        match self {
            Step::FirstChild => "firstChild",
            Step::NextSibling => "nextSibling",
        }
    }
}

/// What a hole holds. Mirrors `view_abi::HoleKind`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HoleKind {
    Child,
    Attribute,
    Property,
    DelegatedEvent,
    Event,
    ClassList,
    Style,
    Spread,
    Component,
}

impl HoleKind {
    /// Whether this kind puts a node into the tree, rather than writing something on a node it
    /// reached.
    ///
    /// The two that do are a dynamic child and a component, and they are anchored identically: the
    /// walk reaches either the element the value is the sole child of, the `<!>` it is inserted
    /// before, or the opening `<!$>` of a hydratable pair. So the walk planner and the target
    /// locator ask this rather than naming [`HoleKind::Child`] twice.
    pub(crate) fn inserts_a_node(self) -> bool {
        matches!(self, HoleKind::Child | HoleKind::Component)
    }

    /// The kind named by a `view_abi::HoleKind` variant.
    fn from_variant(name: &str) -> Option<HoleKind> {
        Some(match name {
            "Child" => HoleKind::Child,
            "Attribute" => HoleKind::Attribute,
            "Property" => HoleKind::Property,
            "DelegatedEvent" => HoleKind::DelegatedEvent,
            "Event" => HoleKind::Event,
            "ClassList" => HoleKind::ClassList,
            "Style" => HoleKind::Style,
            "Spread" => HoleKind::Spread,
            "Component" => HoleKind::Component,
            _ => return None,
        })
    }
}

/// One dynamic position in a template.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Hole {
    /// The walk from the template root to this hole's node.
    pub(crate) path: Vec<Step>,
    pub(crate) kind: HoleKind,
    /// The attribute, property or event name. Empty where the kind takes none.
    pub(crate) name: String,
    pub(crate) reactive: bool,
    /// The effect this hole shares, or `None` for one no shared effect drives.
    pub(crate) effect_group: Option<u32>,
}

/// One `view!` template: its HTML skeleton, its holes in source order, and the delegated events it
/// needs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Template {
    pub(crate) html: String,
    /// Whether the template claims server-rendered nodes rather than cloning.
    pub(crate) hydratable: bool,
    /// Whether the cloner imports the prototype node rather than cloning it, which is what upgrades
    /// a custom element on insertion. The second argument of `_$template`.
    pub(crate) is_import_node: bool,
    /// Whether the template's root is an SVG-only element. The third argument of `_$template`.
    ///
    /// [`Template::html`] already carries the literal `<svg>` wrapper the flag expects, and every
    /// hole's walk is still rooted at the wrapped element, so [`Template::tree`] descends past the
    /// wrapper to match. See that method.
    pub(crate) is_svg: bool,
    pub(crate) holes: Vec<Hole>,
    /// Delegated event names, deduplicated and sorted by the emitter that wrote them.
    pub(crate) events: Vec<String>,
}

impl Template {
    /// Decodes the `static view_abi::TemplateData` that `def_id` names.
    ///
    /// # Errors
    ///
    /// Returns a message naming the field that could not be read, or the version that was found
    /// where [`ABI_VERSION`] was expected.
    pub(crate) fn read(tcx: TyCtxt<'_>, def_id: DefId) -> Result<Template, String> {
        let data = read::read_static(tcx, def_id)?;

        let abi = data.field("abi")?.as_u32("abi")?;
        if abi != ABI_VERSION {
            return Err(format!(
                "it announces view-abi version {abi}, and this backend reads version \
                 {ABI_VERSION}: rebuild the crate and the backend against one `view-abi`"
            ));
        }

        let html = data.field("html")?.as_str("html")?.to_owned();
        let hydratable = data.field("hydratable")?.as_bool("hydratable")?;
        let is_import_node = data.field("is_import_node")?.as_bool("is_import_node")?;
        let is_svg = data.field("is_svg")?.as_bool("is_svg")?;

        let mut holes = Vec::new();
        for (index, hole) in data.field("holes")?.as_seq("holes")?.iter().enumerate() {
            holes.push(Hole::read(hole).map_err(|err| format!("in `holes[{index}]`, {err}"))?);
        }

        let mut events = Vec::new();
        for (index, event) in data.field("events")?.as_seq("events")?.iter().enumerate() {
            events.push(event.as_str(&format!("events[{index}]"))?.to_owned());
        }

        Ok(Template { html, hydratable, is_import_node, is_svg, holes, events })
    }

    /// The node tree the template's HTML describes, rooted where a hole's walk starts.
    ///
    /// Under [`Template::is_svg`] that is not the first node of the HTML. The runtime unwraps two
    /// levels for an SVG template (`t.content.firstChild.firstChild`, CONTRACT-DOM 2.2) because the
    /// HTML carries a literal `<svg>` wrapper the template's own root sits inside, so the walk is
    /// rooted at the wrapper's first child. Rooting it at the wrapper instead lands every walk in
    /// the template one level too high, and nothing else would report it.
    pub(crate) fn tree(&self) -> Tree {
        let tree = Tree::parse(&self.html);
        match self.is_svg {
            true => tree.inside_svg_wrapper(),
            false => tree,
        }
    }

    /// The interning key of this template's cloner: the HTML text and the flags it is built with.
    ///
    /// Never a def path. Two crates that build the same template must name one cloner, and a def
    /// path is spelled relative to whoever printed it (see `naming.rs`).
    ///
    /// The flags are part of the key because they are part of the cloner: two templates with one
    /// HTML text and different flags are two different construction routines, and interning them
    /// together would give whichever was emitted second the first one's `importNode` or unwrap
    /// depth.
    ///
    /// A template with neither flag keys on its HTML alone, which is the majority and keeps their
    /// names where they were. The flagged form cannot collide with it: a template's HTML always
    /// opens with `<`, so no unflagged key can spell the flag prefix.
    fn cloner_key(&self) -> String {
        match (self.is_import_node, self.is_svg) {
            (false, false) => format!("tmpl\u{1}{}", self.html),
            (import, svg) => format!(
                "tmpl\u{1}{}{}\u{1}{}",
                u8::from(import),
                u8::from(svg),
                self.html
            ),
        }
    }

    /// The module level `const` holding this template's cloner, interned into `cgu`.
    ///
    /// One `_$template(html)` per distinct HTML text in the whole program, which is what makes the
    /// runtime's per-cloner memoisation per template rather than per render (CONTRACT-DOM 2.1).
    ///
    /// The call takes its three boolean arguments only when one of them is true, which is what the
    /// reference compiler emits (CONTRACT-DOM 2.4). `isMathML` is always false: the emitter knows
    /// its own namespaces and has no MathML lowering.
    ///
    /// `order` is where the `view!` that built this template was written, which is the order the
    /// cloners have to be declared in; see [`SourceOrder`]. The first instantiation to reach a
    /// given HTML text decides it, exactly as first use does in the reference compiler's output.
    pub(crate) fn cloner(&self, cgu: &CguCx<'_>, order: Option<SourceOrder>) -> Expr {
        let name = cgu.namer.synthetic_name("tmpl", &self.cloner_key());
        // Every use offers its position and the earliest wins, so a template several views build is
        // declared where the first of them is written rather than where codegen happened to reach it
        // first.
        if let Some(order) = order.clone() {
            cgu.order_at_most(&name, order);
        }
        cgu.intern(name.clone(), || {
            let mut arguments = vec![jsast::string(self.html.clone())];
            if self.is_import_node || self.is_svg {
                arguments.push(jsast::boolean(self.is_import_node));
                arguments.push(jsast::boolean(self.is_svg));
                arguments.push(jsast::boolean(false));
            }
            let call = jsast::call(dom_import(cgu, "template"), arguments);
            let item = JsItem::new(
                name.clone(),
                ItemKind::Const,
                jsast::const_(name.as_str(), call),
                Vec::new(),
                Linkage::internal(),
                format!("view! template {}", abbreviated(&self.html)),
            );
            match order {
                Some(order) => item.with_order(order),
                None => item,
            }
        });
        jsast::id(name.into_string())
    }
}

impl Hole {
    /// Decodes one `view_abi::Hole`.
    fn read(value: &ConstVal) -> Result<Hole, String> {
        let path = parse_path(value.field("path")?.as_str("path")?)?;
        let variant = value.field("kind")?.variant("kind")?;
        let kind = HoleKind::from_variant(variant)
            .ok_or_else(|| format!("`{variant}` names no `HoleKind`"))?;
        let name = value.field("name")?.as_str("name")?.to_owned();
        let reactive = value.field("reactive")?.as_bool("reactive")?;
        let group = value.field("effect_group")?.as_u32("effect_group")?;
        let effect_group = (group != NO_EFFECT_GROUP).then_some(group);
        Ok(Hole { path, kind, name, reactive, effect_group })
    }

    /// The walk to the element a [`HoleKind::Child`] hole inserts into, given that its own walk
    /// reaches an anchor.
    ///
    /// An anchor is a child position of its element, so its walk is the element's walk followed by
    /// one `firstChild` and a run of `nextSibling`s. Dropping that tail is the element's walk.
    pub(crate) fn anchor_parent(&self) -> Option<&[Step]> {
        let last = self.path.iter().rposition(|step| *step == Step::FirstChild)?;
        Some(&self.path[..last])
    }
}

/// Parses a hole's walk: `c` for `firstChild`, `n` for `nextSibling`.
fn parse_path(path: &str) -> Result<Vec<Step>, String> {
    path.bytes()
        .map(|byte| match byte {
            b'c' => Ok(Step::FirstChild),
            b'n' => Ok(Step::NextSibling),
            other => Err(format!(
                "`{}` is not a walk step (`c` or `n`)",
                char::from(other).escape_debug()
            )),
        })
        .collect()
}

/// A string as a one line header comment: escaped, and cut short if it is long.
fn abbreviated(text: &str) -> String {
    const LIMIT: usize = 48;
    let mut end = LIMIT.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    match end == text.len() {
        true => format!("{text:?}"),
        false => format!("{:?}...", &text[..end]),
    }
}

/// The local binding a dom-expressions runtime name is imported under.
///
/// One item per name, whose own name *is* the binding it introduces, so the reachability pass
/// keeps exactly the imports something mentions and two crates importing the same name collapse to
/// one item. The `_$` prefix is the convention the reference compiler's output uses, which keeps a
/// diff against it about the code rather than about spelling.
pub(crate) fn dom_import(cgu: &CguCx<'_>, name: &str) -> Expr {
    let local = format!("_${name}");
    let js_name = JsName::new(local.clone());
    let source = crate::opts::get().dom_module.clone();
    cgu.intern(js_name.clone(), || {
        JsItem::new(
            js_name.clone(),
            ItemKind::Import,
            jsast::import_named(vec![(name.to_owned(), local.clone())], source.clone()),
            Vec::new(),
            Linkage { fixed_name: Some(local.clone()), root: false, exported: false },
            source.clone(),
        )
    });
    jsast::id(local)
}

// -------------------------------------------------------------------------------------------
// The template's node tree
// -------------------------------------------------------------------------------------------
