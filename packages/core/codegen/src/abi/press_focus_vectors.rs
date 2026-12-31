//! Conformance vectors of the press that moves the focus ([INV:press-focus-conformance]): presses in scenes with what has the
//! focus after them, and gestures with the sample that is the press, rendered for the C++, Swift, Java and Dart host suites.
//! The caller evaluates the reference (`nativeview_engine::press_focus::conformance`) and passes plain data, so this crate
//! stays engine-free. The web leaves it to the browser, so there are none for TS.

use askama::Template;
use nativeview_abi::{DurationMs, NodeId, TimestampUs};

use super::top_layer_vectors::F;
use super::{CXX, DART, JAVA, SWIFT, render_with_cap};
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

/// Presses in one scene.
#[derive(Debug, Clone)]
pub struct FocusTargetVector {
    /// Unique test case name.
    pub name: &'static str,
    /// Nodes of slots `1..`, each after its parent.
    pub nodes: Vec<FocusTargetNode>,
    /// The presses.
    pub presses: Vec<FocusTargetPress>,
}

/// One node of a scene.
#[derive(Debug, Clone, Copy)]
pub struct FocusTargetNode {
    /// The parent (`NodeId::NULL`: none).
    pub parent: NodeId,
    /// `Interaction.keep_focus_on_press`.
    pub keeps_focus: bool,
    /// The `focusable` scene fact.
    pub is_focusable: bool,
}

/// One press.
#[derive(Debug, Clone, Copy)]
pub struct FocusTargetPress {
    /// What it lands on (`NodeId::NULL`: nothing).
    pub hit: NodeId,
    /// What has the focus before it (`NodeId::NULL`: nothing).
    pub focused: NodeId,
    /// What has the focus after it (`NodeId::NULL`: nothing).
    pub target: NodeId,
}

/// The samples of one gesture.
#[derive(Debug, Clone)]
pub struct FocusPressVector {
    /// Unique test case name.
    pub name: &'static str,
    /// Slop in logical points.
    pub slop: F,
    /// Time of a long press.
    pub long_press_ms: DurationMs,
    /// The samples, in order.
    pub samples: Vec<FocusPressStep>,
}

/// One sample, and whether it is the press that moves the focus.
#[derive(Debug, Clone, Copy)]
pub struct FocusPressStep {
    /// `NV_INTERACTION_EVENT_*`.
    pub event: u8,
    /// The contact.
    pub id: u32,
    /// `NV_POINTER_TYPE_*`.
    pub pointer_type: u8,
    /// W3C `button`.
    pub button: u8,
    /// Position from the left.
    pub x: F,
    /// Position from the top.
    pub y: F,
    /// When it happened.
    pub timestamp_us: TimestampUs,
    /// `NV_POINTER_OUTCOME_*` of the core for it.
    pub outcome: u32,
    /// Whether the focus moves before the app hears of it.
    pub before: bool,
    /// Whether the focus moves after the app heard of it.
    pub after: bool,
}

macro_rules! vector_templates {
    ($($name:ident: $path:literal;)*) => {$(
        #[derive(Template)]
        #[template(path = $path, escape = "none")]
        struct $name<'a> {
            targets: &'a [FocusTargetVector],
            presses: &'a [FocusPressVector],
        }
    )*};
}

vector_templates! {
    CxxPressFocus: "c/press_focus_vectors.hpp";
    SwiftPressFocus: "swift/PressFocusVectors.swift";
    JavaPressFocus: "java/PressFocusVectors.java";
    DartPressFocus: "dart/press_focus_vectors.dart";
}

/// The vector files of the four host suites with a focus of their own.
pub fn generate_press_focus_vector_files(
    targets: &[FocusTargetVector],
    presses: &[FocusPressVector],
) -> Result<Vec<GeneratedFile>, CodegenError> {
    let plain = |s: &str| s.bytes().all(|b| (b' '..=b'~').contains(&b) && !matches!(b, b'"' | b'\'' | b'\\' | b'$'));
    let is_malformed = |case: &&FocusTargetVector| {
        !plain(case.name)
            || case.presses.is_empty()
            || case.nodes.iter().enumerate().any(|(before, node)| node.parent.index() > before)
    };
    let bad_target = targets.iter().find(is_malformed).map(|case| case.name);
    let bad_press = presses.iter().find(|case| !plain(case.name) || case.samples.is_empty()).map(|case| case.name);
    if let Some(bad) = bad_target.or(bad_press) {
        return Err(CodegenError::validation(format!("press-focus vector `{bad}` is malformed")));
    }
    const CAP: usize = 64 * 1024;
    Ok(vec![
        render_with_cap(
            &CxxPressFocus { targets, presses },
            format!("{CXX}/tests/press_focus_vectors.generated.hpp"),
            CAP,
        )?,
        render_with_cap(
            &SwiftPressFocus { targets, presses },
            format!("{SWIFT}/Tests/NativeViewHostTests/PressFocusVectors.generated.swift"),
            CAP,
        )?,
        render_with_cap(
            &JavaPressFocus { targets, presses },
            format!("{JAVA}/test/java/io/github/nativeview/host/generated/PressFocusVectors.java"),
            CAP,
        )?,
        render_with_cap(
            &DartPressFocus { targets, presses },
            format!("{DART}/test/src/press_focus_vectors.generated.dart"),
            CAP,
        )?,
    ])
}
