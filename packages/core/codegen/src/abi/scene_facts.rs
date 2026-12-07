//! Typed scene-fact accessors ([INV:scene-facts-registered]) for all five host `SceneReader`s,
//! rendered from `nativeview_abi::SceneFact::ALL`: per language, the fact ids, the table resolver
//! (exactly one entry per registered fact, matching stride and count, validated elements) and one
//! typed accessor per fact. A fact added to the registry reaches every reader by regeneration.
//! The same files carry `nativeview_abi::CLOSE_REQUEST_KEYS` (named constants + `isCloseRequestKey`), the
//! one close-key list of every host ([INV:close-request-single-path]).

use askama::Template;
use nativeview_abi::{SceneFact, SceneFactElem, SceneFactShape, CLOSE_REQUEST_KEYS};

use super::model::U64Split;
use super::{render, spell, CXX, DART, JAVA, SWIFT, TS};
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

/// One registered fact, as the templates see it.
#[derive(Debug)]
pub struct FactView {
    /// Snake-case name (`top_layer_states`).
    pub name: &'static str,
    /// Deterministic 64-bit fact ID split into 32-bit halves.
    pub id: U64Split,
    /// One element per node slot (else one scalar).
    pub per_node: bool,
    /// `u32` `NodeId` elements.
    pub node_id: bool,
    /// Four little-endian finite `f32` elements (`[x, y, w, h]`, 16 bytes).
    pub f32x4: bool,
    /// Little-endian `u32` (4 bytes, all bit patterns valid).
    pub u32_val: bool,
    /// Maximum valid value for `u8` enum-like facts (`0` for non-`u8` facts).
    pub u8_max: u8,
    /// Element byte stride in the scene fact slab.
    pub stride: u32,
    /// Human-readable documentation string for this fact.
    pub doc: &'static str,
    /// Bit of this fact in a resolver's "seen" mask (its `SceneFact::ALL` position).
    pub bit: u32,
}

impl FactView {
    /// Returns the `lowerCamelCase` fact identifier.
    pub fn camel(&self) -> String {
        spell::camel(self.name)
    }
    /// Returns the `PascalCase` fact identifier.
    pub fn pascal(&self) -> String {
        spell::pascal(self.name)
    }
    /// Returns the `SCREAMING_SNAKE_CASE` fact identifier.
    pub fn screaming(&self) -> String {
        spell::screaming(self.name)
    }
}

/// One close-request key (`nativeview_abi::CLOSE_REQUEST_KEYS`), as the templates see it.
#[derive(Debug)]
pub struct CloseKeyView {
    /// The W3C `KeyboardEvent.key` value (`GoBack`).
    pub value: &'static str,
    /// Snake-case spelling (`go_back`).
    name: String,
}

impl CloseKeyView {
    fn new(value: &'static str) -> Self {
        let mut name = String::with_capacity(value.len() + 2);
        for (i, c) in value.chars().enumerate() {
            if c.is_ascii_uppercase() && i > 0 {
                name.push('_');
            }
            name.push(c.to_ascii_lowercase());
        }
        Self { value, name }
    }
    /// Returns the `lowerCamelCase` key constant name.
    pub fn camel(&self) -> String {
        spell::camel(&self.name)
    }
    /// Returns the `PascalCase` key constant name.
    pub fn pascal(&self) -> String {
        spell::pascal(&self.name)
    }
    /// Returns the `SCREAMING_SNAKE_CASE` key constant name.
    pub fn screaming(&self) -> String {
        spell::screaming(&self.name)
    }
}

/// Every registered fact, plus the close-request keys.
#[derive(Debug)]
pub struct SceneFactsModel {
    /// All registered scene facts in `SceneFact::ALL` order.
    pub facts: Vec<FactView>,
    /// All registered close-request keys in `CLOSE_REQUEST_KEYS` order.
    pub close_keys: Vec<CloseKeyView>,
}

impl SceneFactsModel {
    /// The "every fact seen" bit mask a resolver checks (bit `i` = fact `i`).
    pub fn all_mask(&self) -> u32 {
        (1u32 << self.facts.len()) - 1
    }

    /// Builds the model from `nativeview_abi::SceneFact::ALL` and `CLOSE_REQUEST_KEYS`.
    pub fn new() -> Self {
        let facts: Vec<FactView> = SceneFact::ALL
            .iter()
            .enumerate()
            .map(|(bit, &f)| {
                let (node_id, f32x4, u32_val, u8_max) = match f.elem() {
                    SceneFactElem::U8 { max } => (false, false, false, max),
                    SceneFactElem::NodeId => (true, false, false, 0),
                    SceneFactElem::F32x4 => (false, true, false, 0),
                    SceneFactElem::U32 => (false, false, true, 0),
                };
                FactView {
                    name: f.name(),
                    id: U64Split::new(f.id()),
                    per_node: f.shape() == SceneFactShape::PerNode,
                    node_id,
                    f32x4,
                    u32_val,
                    u8_max,
                    stride: f.elem().stride(),
                    doc: f.doc(),
                    bit: bit as u32,
                }
            })
            .collect();
        let close_keys = CLOSE_REQUEST_KEYS.iter().map(|&k| CloseKeyView::new(k)).collect();
        Self { facts, close_keys }
    }
}

impl Default for SceneFactsModel {
    fn default() -> Self {
        Self::new()
    }
}

macro_rules! fact_templates {
    ($($name:ident: $path:literal;)*) => {$(
        #[derive(Template)]
        #[template(path = $path, escape = "none")]
        struct $name<'a> {
            m: &'a SceneFactsModel,
        }
    )*};
}

fact_templates! {
    CxxFacts: "c/nv/generated/scene_facts.hpp";
    SwiftFacts: "swift/SceneFacts.swift";
    JavaFacts: "java/NvSceneFacts.java";
    DartFacts: "dart/scene_facts.dart";
    TsFacts: "ts/scene_facts.ts";
}

/// The five generated fact-accessor files.
pub fn generate_scene_fact_files() -> Result<Vec<GeneratedFile>, CodegenError> {
    let m = SceneFactsModel::new();
    Ok(vec![
        render(&CxxFacts { m: &m }, format!("{CXX}/include/nv/generated/nv_scene_facts.generated.hpp"))?,
        render(&SwiftFacts { m: &m }, format!("{SWIFT}/Sources/NativeViewHost/SceneFacts.generated.swift"))?,
        render(&JavaFacts { m: &m }, format!("{JAVA}/main/java/io/github/nativeview/host/generated/NvSceneFacts.java"))?,
        render(&DartFacts { m: &m }, format!("{DART}/lib/src/generated/scene_facts.generated.dart"))?,
        render(&TsFacts { m: &m }, format!("{TS}/src/generated/scene_facts.generated.ts"))?,
    ])
}
