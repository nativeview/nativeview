//! `nv new scene-fact <name>` ([INV:scene-facts-registered]): declares a fact in the
//! `scene_facts!` registry, adds its arm to the runtime publisher's one `source` match and a
//! derivation stub on `LaidOutScene`. Host accessors come from `nv codegen abi`; nothing else
//! spells the fact.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use crate::workspace::read;
use crate::{PlannedFile, ScaffoldError};

/// The registry every fact is declared in.
pub const REGISTRY: &str = "packages/core/abi/src/runtime/scene_facts.rs";
/// The runtime publisher whose `source` match derives every fact.
pub const PUBLISHER: &str = "packages/core/runtime/src/scene_facts.rs";
/// The `LaidOutScene` module tree the derivation stub joins.
pub const SCENE_MOD: &str = "packages/core/layout/src/scene/mod.rs";

/// The opening of the registry macro invocation.
const REGISTRY_OPEN: &str = "scene_facts! {\n";
/// The opening of the publisher's `source` match.
const SOURCE_OPEN: &str = "    match fact {\n";
/// The `mod` line the stub's `mod` line follows.
const SCENE_MOD_ANCHOR: &str = "mod close_request;\n";

/// How many elements a fact holds, and of which type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FactShape {
    /// One node id (`0`: none).
    Scalar,
    /// One `u8` per node slot, `0..=max`.
    PerNode { max: u8 },
}

impl FromStr for FactShape {
    type Err = ScaffoldError;

    /// `scalar`, or `per-node:<max>`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.split_once(':') {
            None if s == "scalar" => Ok(Self::Scalar),
            Some(("per-node", max)) => max
                .parse()
                .map(|max| Self::PerNode { max })
                .map_err(|_| ScaffoldError(format!("`{max}` is no u8 maximum (`per-node:<0..=255>`)"))),
            _ => Err(ScaffoldError(format!("unknown shape `{s}` (`scalar` or `per-node:<max>`)"))),
        }
    }
}

impl fmt::Display for FactShape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scalar => f.write_str("scalar"),
            Self::PerNode { max } => write!(f, "per-node:{max}"),
        }
    }
}

/// What `nv new scene-fact` was asked to create.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneFactRequest {
    /// Snake-case fact name (`nv.fact.<name>`, accessor names).
    pub name: String,
    pub shape: FactShape,
    /// One-line host-facing description (the generated accessors' doc comment).
    pub doc: String,
}

/// Everything `nv new scene-fact` writes, rendered in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneFactPlan {
    pub request: SceneFactRequest,
    /// `CamelCase` variant name.
    pub variant: String,
    pub files: Vec<PlannedFile>,
}

/// Validates `request` against the registry at `repo_root` and renders every edit.
///
/// # Errors
/// An invalid or taken name, an empty or multi-line doc, or a repository whose registry,
/// publisher or scene module lack the anchors the edits need.
pub fn plan_scene_fact(repo_root: &Path, request: &SceneFactRequest) -> Result<SceneFactPlan, ScaffoldError> {
    let name = request.name.as_str();
    let valid = name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.split('_').all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
    if !valid {
        return Err(ScaffoldError(format!(
            "`{name}` is not a snake_case fact name (lowercase letters and digits in `_`-joined words, starting with a letter, <= 32 bytes)"
        )));
    }
    let doc = request.doc.trim();
    if doc.is_empty() || doc.contains(['\n', '"', '\\']) {
        return Err(ScaffoldError("--doc must be one line without quotes or backslashes".into()));
    }
    let variant: String = name.split('_').map(|w| w[..1].to_ascii_uppercase() + &w[1..]).collect();

    let registry = read(repo_root, REGISTRY)?;
    if registry.contains(&format!("name: \"{name}\"")) || registry.contains(&format!("    {variant} {{")) {
        return Err(ScaffoldError(format!("scene fact `{name}` already exists")));
    }
    let elem = match request.shape {
        FactShape::Scalar => "NodeId".to_string(),
        FactShape::PerNode { max } => format!("U8 {{ max: {max} }}"),
    };
    let shape = match request.shape {
        FactShape::Scalar => "Scalar",
        FactShape::PerNode { .. } => "PerNode",
    };
    let block = format!(
        "    /// {doc}\n    {variant} {{\n        name: \"{name}\",\n        shape: {shape},\n        elem: {elem},\n        doc: \"{doc}\",\n    }},\n"
    );
    let registry = append_in_block(&registry, REGISTRY, REGISTRY_OPEN, &block)?;

    // A scalar comes straight from the scene; a per-node column is derived into the publisher's
    // own buffer, zero-filled to the store's capacity first, so it is always a full column
    // (`count == node_capacity`) every reader accepts.
    let (arm, fill) = match request.shape {
        FactShape::Scalar => (format!("FactSource::Scalar(scene.{name}())"), String::new()),
        FactShape::PerNode { .. } => (
            format!("FactSource::Derived(fill_{name})"),
            format!(
                "\n/// The `{name}` fact over `capacity` slots (`nv new scene-fact`): every slot starts at `0`, then\n\
                 /// `LaidOutScene::{name}` writes the slots it knows.\n\
                 fn fill_{name}(out: &mut Vec<u8>, frame: FactFrame<'_>, capacity: usize) {{\n\
                 \x20   out.clear();\n\
                 \x20   out.resize(capacity, 0);\n\
                 \x20   frame.scene.{name}(out);\n\
                 }}\n"
            ),
        ),
    };
    let arm = format!("        SceneFact::{variant} => {arm},\n");
    let publisher = append_in_block(&read(repo_root, PUBLISHER)?, PUBLISHER, SOURCE_OPEN, &arm)? + &fill;

    let scene_mod = read(repo_root, SCENE_MOD)?;
    let at = scene_mod
        .find(SCENE_MOD_ANCHOR)
        .ok_or_else(|| ScaffoldError(format!("{SCENE_MOD} has no `{}` line", SCENE_MOD_ANCHOR.trim_end())))?
        + SCENE_MOD_ANCHOR.len();
    let scene_mod = format!("{}mod fact_{name};\n{}", &scene_mod[..at], &scene_mod[at..]);

    let (import, signature, body, contract) = match request.shape {
        FactShape::Scalar => (
            "use nativeview_store::NodeId;\n\n",
            format!("pub fn {name}(&self) -> Option<NodeId>"),
            "None",
            "The runtime publishes it every frame (`None`: `0`, no node).".to_string(),
        ),
        FactShape::PerNode { max } => (
            "",
            format!("pub fn {name}(&self, slots: &mut [u8])"),
            "let _ = slots;",
            format!(
                "Write `slots[index]` (`0..={max}`) for node slot `index`; the runtime zero-fills every\n\
                 \x20   /// slot first and recomputes the column on store commits or when tracked inputs change."
            ),
        ),
    };
    let stub = format!(
        "//! The `{name}` scene fact ([INV:scene-facts-registered]): {doc}\n\
         \n\
         {import}use super::LaidOutScene;\n\
         use crate::StoreLayoutEngine;\n\
         \n\
         impl<L: StoreLayoutEngine> LaidOutScene<L> {{\n\
         \x20   /// {doc}\n\
         \x20   ///\n\
         \x20   /// Derive it from this frame's scene. {contract}\n\
         \x20   {signature} {{\n\
         \x20       {body}\n\
         \x20   }}\n\
         }}\n"
    );

    Ok(SceneFactPlan {
        request: request.clone(),
        variant,
        files: vec![
            PlannedFile { rel: REGISTRY.into(), content: registry, edits_existing: true },
            PlannedFile { rel: PUBLISHER.into(), content: publisher, edits_existing: true },
            PlannedFile { rel: SCENE_MOD.into(), content: scene_mod, edits_existing: true },
            PlannedFile { rel: format!("packages/core/layout/src/scene/fact_{name}.rs"), content: stub, edits_existing: false },
        ],
    })
}

/// `text` with `insert` placed before the line closing the block that `open` starts (the first
/// line after it indented like `open`'s own line and starting with `}`).
fn append_in_block(text: &str, rel: &str, open: &str, insert: &str) -> Result<String, ScaffoldError> {
    let start = text.find(open).ok_or_else(|| ScaffoldError(format!("{rel} has no `{}`", open.trim())))? + open.len();
    let indent = &open[..open.len() - open.trim_start().len()];
    let close = format!("\n{indent}}}");
    let end = text[start - 1..]
        .find(&close)
        .map(|i| start - 1 + i + 1)
        .ok_or_else(|| ScaffoldError(format!("{rel}: `{}` block never closes", open.trim())))?;
    Ok(format!("{}{insert}{}", &text[..end], &text[end..]))
}
