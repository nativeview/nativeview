//! Scroll-snap conformance vectors ([INV:scroll-snap-conformance]): scenes with items at every depth, and
//! where the Rust reference comes to rest in them, rendered for the C++, Swift, Java and Dart host suites.
//! The caller evaluates the reference (`nativeview_layout::scene::scroll_snap_conformance`) and passes plain
//! data, so this crate stays layout-free. The web leaves it to the browser, so there are none for TS.

use askama::Template;
use nativeview_abi::NodeId;

use super::top_layer_vectors::F;
use super::{CXX, DART, JAVA, SWIFT, render_with_cap};
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

/// One scene, the gestures that end in it, and the answers of the reference. Enumerations are the raw
/// values of the tables and of the `box_kinds` fact.
#[derive(Debug, Clone)]
pub struct SnapVector {
    /// Unique test case name.
    pub name: &'static str,
    /// The scroll container.
    pub container: NodeId,
    /// `Scroll.scroll_snap_axis` of the container.
    pub axis: u8,
    /// `Scroll.scroll_snap_strictness` of the container.
    pub strictness: u8,
    /// `[top, right, bottom, left]` `scroll-padding` of the container.
    pub padding: [u16; 4],
    /// Whether the container and what is in it is right to left.
    pub is_rtl: bool,
    /// Width of what scrolls.
    pub content_width: F,
    /// Height of what scrolls.
    pub content_height: F,
    /// Nodes of slots `1..`, each after its parent. Children are in document order.
    pub nodes: Vec<SnapVectorNode>,
    /// The snap items, in document order.
    pub items: Vec<NodeId>,
    /// Gestures, and where they come to rest.
    pub flings: Vec<SnapVectorFling>,
}

/// One node of a scene.
#[derive(Debug, Clone, Copy)]
pub struct SnapVectorNode {
    /// The parent (`NodeId::NULL`: none).
    pub parent: NodeId,
    /// Absolute left edge.
    pub x: F,
    /// Absolute top edge.
    pub y: F,
    /// Box width.
    pub width: F,
    /// Box height.
    pub height: F,
    /// `NV_BOX_KIND_*`.
    pub box_kind: u8,
    /// Whether it is hoisted into the top layer.
    pub is_top_layer: bool,
    /// `Layout.position`.
    pub position: u8,
    /// `Layout.scroll_snap_align`.
    pub align: u8,
    /// `Layout.scroll_snap_stop`.
    pub stop: u8,
    /// `Scroll.axes`, or `-1` without a `Scroll` row.
    pub axes: i16,
    /// `Visual.overflow_x` and `Visual.overflow_y`.
    pub overflow: u8,
}

/// A gesture that ends at `current` along one axis and would come to rest at `projected`.
#[derive(Debug, Clone, Copy)]
pub struct SnapVectorFling {
    /// Whether it moves along the horizontal axis.
    pub is_horizontal: bool,
    /// Offset where it ends.
    pub current: F,
    /// Offset where scrolling would stop without snap items.
    pub projected: F,
    /// Offset where it comes to rest.
    pub offset: F,
    /// Index of the item there, or `-1` when no item holds it.
    pub item: i64,
}

macro_rules! vector_templates {
    ($($name:ident: $path:literal;)*) => {$(
        #[derive(Template)]
        #[template(path = $path, escape = "none")]
        struct $name<'a> {
            cases: &'a [SnapVector],
        }
    )*};
}

vector_templates! {
    CxxScrollSnap: "c/scroll_snap_vectors.hpp";
    SwiftScrollSnap: "swift/ScrollSnapVectors.swift";
    JavaScrollSnap: "java/ScrollSnapVectors.java";
    DartScrollSnap: "dart/scroll_snap_vectors.dart";
}

/// The vector files of the four host suites with a scroll-snap walk of their own.
pub fn generate_scroll_snap_vector_files(cases: &[SnapVector]) -> Result<Vec<GeneratedFile>, CodegenError> {
    let plain = |s: &str| s.bytes().all(|b| (b' '..=b'~').contains(&b) && !matches!(b, b'"' | b'\'' | b'\\' | b'$'));
    let is_malformed = |case: &&SnapVector| {
        let is_there = |id: &NodeId| (1..=case.nodes.len()).contains(&id.index());
        !plain(case.name)
            || !is_there(&case.container)
            || case.nodes.iter().enumerate().any(|(before, node)| node.parent.index() > before)
            || !case.items.iter().all(is_there)
    };
    if let Some(bad) = cases.iter().find(is_malformed) {
        return Err(CodegenError::validation(format!("scroll-snap vector `{}` is malformed", bad.name)));
    }
    const CAP: usize = 64 * 1024;
    Ok(vec![
        render_with_cap(&CxxScrollSnap { cases }, format!("{CXX}/tests/scroll_snap_vectors.generated.hpp"), CAP)?,
        render_with_cap(
            &SwiftScrollSnap { cases },
            format!("{SWIFT}/Tests/NativeViewHostTests/ScrollSnapVectors.generated.swift"),
            CAP,
        )?,
        render_with_cap(
            &JavaScrollSnap { cases },
            format!("{JAVA}/test/java/io/github/nativeview/host/generated/ScrollSnapVectors.java"),
            CAP,
        )?,
        render_with_cap(&DartScrollSnap { cases }, format!("{DART}/test/src/scroll_snap_vectors.generated.dart"), CAP)?,
    ])
}
