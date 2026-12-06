//! End to end on a live `view!` `ReactiveSurface`: for every Tier-1 case, the `view_diff` patch
//! applied to a surface mounted from `before.rs` must leave its store byte-identical (full `NV02`
//! keyframe) to a fresh render of the edited `after.rs` item, without remounting. Edits that need
//! a rebuild must classify as such.
//!
//! Each case diffs the real `before.rs` text against the same text with only that case's item
//! replaced by its `after.rs` version, under the `rel_file` `view!` itself anchors `before.rs`
//! with, so the emitted `AnchorKey`s address the compiled baseline.

#![cfg(debug_assertions)]

#[path = "hot_reload_equivalence/after.rs"]
mod after;
#[path = "hot_reload_equivalence/before.rs"]
mod before;

use std::cell::Cell;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_cli::view_diff::{ViewDiffOutcome, diff_view_source};
use nativeview_engine::HotPatchMsg;
use nativeview_reactive::Signal;
use nativeview_store::NodeId;
use nativeview_store::wire::WireEncoder;
use nativeview_view::prelude::*;
use nativeview_view_syntax::{LexTables, resolve_workspace_rel_file};

const BEFORE: &str = include_str!("hot_reload_equivalence/before.rs");
const AFTER: &str = include_str!("hot_reload_equivalence/after.rs");

/// The `rel_file` `view!` resolves for `before.rs` (the anchor namespace of the live surface).
fn before_rel_file() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/hot_reload_equivalence/before.rs");
    resolve_workspace_rel_file(&path, None)
}

/// Byte range of the item `fn <name>` (including a leading `pub` and `#[...]` attributes).
#[expect(clippy::panic, reason = "test helper: a missing fixture item fails the test")]
fn item_range(src: &str, name: &str) -> Range<usize> {
    let tables = LexTables::tokenize(src).expect("fixture lexes");
    let lex = tables.lex(src);
    let fn_tok = (0..lex.len().saturating_sub(1))
        .find(|&i| lex.is_ident(i, "fn") && lex.is_ident(i + 1, name))
        .unwrap_or_else(|| panic!("fixture item `fn {name}` missing"));
    let body = (fn_tok..lex.len())
        .find(|&i| lex.is_punct(i, b'{'))
        .expect("fn body");
    let mut first = fn_tok;
    if first > 0 && lex.is_ident(first - 1, "pub") {
        first -= 1;
    }
    let mut start = lex.tokens[first].start;
    // Attributes such as `#[component]` directly above the item.
    while let Some(line_end) = src[..start].trim_end().rfind('\n').map(|i| i + 1) {
        let prev = src[..start].trim_end();
        let line = &prev[line_end.min(prev.len())..];
        if !(line.trim_start().starts_with("#[") && line.ends_with(']')) {
            break;
        }
        start = line_end + line.len() - line.trim_start().len();
    }
    start..lex.tokens[lex.close(body)].end
}

/// `before.rs` with only item `name` replaced by its `after.rs` version.
fn edited_source(name: &str) -> String {
    let b = item_range(BEFORE, name);
    let a = item_range(AFTER, name);
    format!("{}{}{}", &BEFORE[..b.start], &AFTER[a], &BEFORE[b.end..])
}

fn diff_case(name: &str) -> ViewDiffOutcome {
    let edited = edited_source(name);
    assert_ne!(edited, BEFORE, "case `{name}` must edit its item");
    diff_view_source(&before_rel_file(), BEFORE, &edited, 7)
}

fn keyframe(surface: &ReactiveSurface) -> Vec<u8> {
    let mut out = Vec::new();
    WireEncoder::default().encode_full(surface.store(), &mut out);
    out
}

#[expect(clippy::panic, reason = "test assertion with a byte-offset diagnostic")]
fn assert_same_scene(patched: &ReactiveSurface, fresh: &ReactiveSurface, case: &str) {
    let (p, f) = (keyframe(patched), keyframe(fresh));
    if p != f {
        let at = p.iter().zip(&f).position(|(a, b)| a != b).unwrap_or(p.len().min(f.len()));
        panic!(
            "case `{case}`: patched scene differs from a fresh render at byte {at} \
             (patched {} bytes, fresh {} bytes)\npatched: {:?}\nfresh:   {:?}",
            p.len(),
            f.len(),
            &p[at.saturating_sub(16)..(at + 32).min(p.len())],
            &f[at.saturating_sub(16)..(at + 32).min(f.len())],
        );
    }
}

#[expect(clippy::panic, reason = "test helper: a non-Tier-1 outcome fails the test")]
fn tier1_messages(case: &str) -> Vec<HotPatchMsg> {
    match diff_case(case) {
        ViewDiffOutcome::Tier1Patch { messages, .. } => {
            assert!(!messages.is_empty(), "case `{case}`: empty Tier-1 patch");
            messages
        }
        other => panic!("case `{case}`: expected a Tier-1 patch, got {other:?}"),
    }
}

/// Every node id of the mounted tree in pre-order (proves the patch did not remount).
fn node_ids(surface: &ReactiveSurface) -> Vec<NodeId> {
    let store = surface.store();
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = store.children(NodeId::ROOT).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        out.push(id);
        stack.extend(store.children(id).iter().rev());
    }
    out
}

/// Mounts `before`, applies the case's Tier-1 messages, and compares with a fresh `after` mount.
fn check_equivalent<VB: View + 'static, VA: View + 'static>(
    case: &str,
    before: impl FnOnce() -> VB + 'static,
    after: impl FnOnce() -> VA + 'static,
) -> (ReactiveSurface, ReactiveSurface) {
    let messages = tier1_messages(case);
    let mut patched = ReactiveSurface::new(SurfaceId::ROOT, before);
    patched.reconcile(FrameId(1));
    let mut fresh = ReactiveSurface::new(SurfaceId::ROOT, after);
    fresh.reconcile(FrameId(1));
    let before_scene = keyframe(&patched);
    assert_ne!(before_scene, keyframe(&fresh), "case `{case}`: edit must change the scene");

    let ids = node_ids(&patched);
    for msg in &messages {
        assert!(patched.enqueue_hot_patch(msg), "case `{case}`: patch rejected: {msg:?}");
    }
    patched.reconcile(FrameId(2));
    assert_eq!(node_ids(&patched), ids, "case `{case}`: hot patch remounted nodes");
    assert_same_scene(&patched, &fresh, case);
    (patched, fresh)
}

#[test]
fn text_literal_patch_matches_fresh_render() {
    check_equivalent("text_literal", before::text_literal, after::text_literal);
}

#[test]
fn attribute_patch_matches_fresh_render() {
    check_equivalent("attribute", before::attribute, after::attribute);
}

#[test]
fn style_patch_matches_fresh_render() {
    check_equivalent("style", before::style, after::style);
}

#[test]
fn combined_text_and_style_patch_matches_fresh_render() {
    check_equivalent("text_and_style", before::text_and_style, after::text_and_style);
}

#[test]
fn nested_component_patch_matches_fresh_render() {
    check_equivalent("Badge", before::nested_component, after::nested_component);
}

/// A root closure creating its `count` signal inside the surface's runtime, plus a handle to it.
fn with_count<V: View + 'static>(
    root: fn(Signal<i32>) -> V,
) -> (impl FnOnce() -> V + 'static, Rc<Cell<Option<Signal<i32>>>>) {
    let handle = Rc::new(Cell::new(None));
    let h = Rc::clone(&handle);
    let mount = move || {
        // `2` sits between the `control_flow` conditions (`> 1` before, `> 2` after).
        let count = Signal::new(2i32);
        h.set(Some(count));
        root(count)
    };
    (mount, handle)
}

#[test]
fn signal_bound_node_patch_matches_fresh_render_and_stays_reactive() {
    let (before_root, pc) = with_count(before::signal_bound);
    let (after_root, fc) = with_count(after::signal_bound);
    let (mut patched, mut fresh) = check_equivalent("signal_bound", before_root, after_root);
    let (pc, fc) = (pc.get().expect("mounted"), fc.get().expect("mounted"));
    patched.run_in_runtime(|| pc.set(42));
    fresh.run_in_runtime(|| fc.set(42));
    patched.reconcile(FrameId(3));
    fresh.reconcile(FrameId(2));
    assert_same_scene(&patched, &fresh, "signal_bound after signal write");
}

#[test]
fn comment_only_edit_is_a_no_op() {
    assert_eq!(diff_case("comment_only"), ViewDiffOutcome::NoOp);
}

#[test]
fn structural_and_logic_edits_fall_back_to_rebuild() {
    for case in [
        "add_child",
        "remove_child",
        "tag_change",
        "interpolation_change",
        "control_flow",
        "logic_outside_view",
        "composite_call_change",
    ] {
        match diff_case(case) {
            ViewDiffOutcome::NeedsRebuild { reason } => assert!(!reason.is_empty(), "{case}"),
            other => panic!("case `{case}` must need a rebuild, got {other:?}"),
        }
    }
}

/// The fallback fixtures are real code: both sides mount, and every rebuild-class edit really
/// changes the rendered scene (so a Tier-1 patch could not have stood in for the rebuild), while
/// the comment-only edit renders identically.
#[test]
fn fallback_fixtures_render() {
    fn scene<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Vec<u8> {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, root);
        surface.reconcile(FrameId(1));
        assert!(!node_ids(&surface).is_empty());
        keyframe(&surface)
    }
    let changed = [
        ("add_child", scene(before::add_child), scene(after::add_child)),
        ("remove_child", scene(before::remove_child), scene(after::remove_child)),
        ("tag_change", scene(before::tag_change), scene(after::tag_change)),
        (
            "interpolation_change",
            scene(with_count(before::interpolation_change).0),
            scene(with_count(after::interpolation_change).0),
        ),
        (
            "control_flow",
            scene(with_count(before::control_flow).0),
            scene(with_count(after::control_flow).0),
        ),
        ("logic_outside_view", scene(before::logic_outside_view), scene(after::logic_outside_view)),
        (
            "composite_call_change",
            scene(before::composite_call_change),
            scene(after::composite_call_change),
        ),
    ];
    for (case, before_scene, after_scene) in changed {
        assert_ne!(before_scene, after_scene, "case `{case}` must change the rendered scene");
    }
    assert_eq!(scene(before::comment_only), scene(after::comment_only));
}
