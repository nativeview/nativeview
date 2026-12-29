//! End to end on a live `view!` `ReactiveSurface`: what `nv dev` sends for each case leaves the store
//! of a surface mounted from `before.rs` byte-identical (full `NV02` keyframe) to a fresh render of the
//! edited `after.rs` item, without remounting. Everything else needs a build.
//!
//! Each case compares the real `before.rs` with the same text in which only that case's item is
//! replaced by its `after.rs` version, so the places are those of the compiled `before.rs`.

#[path = "hot_reload_equivalence/after.rs"]
mod after;
#[path = "hot_reload_equivalence/before.rs"]
mod before;

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_codec::NvEncode;
use nativeview_edit::{LiveEdit, NeedsBuild, live_edits};
use nativeview_reactive::Signal;
use nativeview_store::NodeId;
use nativeview_store::wire::WireEncoder;
use nativeview_style_live::Edit;
use nativeview_view::prelude::*;
use nativeview_view_syntax::LexTables;

const BEFORE: &str = include_str!("hot_reload_equivalence/before.rs");
const AFTER: &str = include_str!("hot_reload_equivalence/after.rs");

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

fn diff_case(name: &str) -> Result<Vec<LiveEdit>, NeedsBuild> {
    let edited = edited_source(name);
    assert_ne!(edited, BEFORE, "case `{name}` must edit its item");
    live_edits(BEFORE, &edited)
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

#[expect(clippy::panic, reason = "test helper: a case that needs a build fails the test")]
fn message(case: &str) -> Vec<u8> {
    let edits = diff_case(case).unwrap_or_else(|why| panic!("case `{case}` needs a build: {why}"));
    assert!(!edits.is_empty(), "case `{case}`: nothing to show");
    let file = before::FILE;
    let edit = |e: LiveEdit| Edit { file: file.to_owned(), line: e.line, column: e.column, code: e.code };
    edits.into_iter().map(edit).collect::<Vec<_>>().encode_to_vec().expect("edits can be sent")
}

/// Edits belong to the process: one test at a time.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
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

/// Mounts `before`, shows it the edits of the case, and compares with a fresh `after` mount.
fn check_equivalent<VB: View + 'static, VA: View + 'static>(
    case: &str,
    before: impl FnOnce() -> VB + 'static,
    after: impl FnOnce() -> VA + 'static,
) -> (ReactiveSurface, ReactiveSurface) {
    let edits = message(case);
    let mut patched = ReactiveSurface::new(SurfaceId::ROOT, before);
    patched.reconcile(FrameId(1));
    let mut fresh = ReactiveSurface::new(SurfaceId::ROOT, after);
    fresh.reconcile(FrameId(1));
    let before_scene = keyframe(&patched);
    assert_ne!(before_scene, keyframe(&fresh), "case `{case}`: edit must change the scene");

    let ids = node_ids(&patched);
    let edit_res = patched.set_source_edits(&edits);
    assert!(edit_res.is_ok(), "case `{case}`: {:?}", edit_res.err());
    patched.reconcile(FrameId(2));
    assert_eq!(node_ids(&patched), ids, "case `{case}`: the edits remounted nodes");
    assert_same_scene(&patched, &fresh, case);
    (patched, fresh)
}

#[test]
fn text_literal_patch_matches_fresh_render() {
    let _alone = alone();
    check_equivalent("text_literal", before::text_literal, after::text_literal);
}

#[test]
fn attribute_patch_matches_fresh_render() {
    let _alone = alone();
    check_equivalent("attribute", before::attribute, after::attribute);
}

#[test]
fn style_patch_matches_fresh_render() {
    let _alone = alone();
    check_equivalent("style", before::style, after::style);
}

#[test]
fn combined_text_and_style_patch_matches_fresh_render() {
    let _alone = alone();
    check_equivalent("text_and_style", before::text_and_style, after::text_and_style);
}

#[test]
fn nested_component_patch_matches_fresh_render() {
    let _alone = alone();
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
    let _alone = alone();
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
fn text_around_an_expression_matches_fresh_render_and_stays_reactive() {
    let _alone = alone();
    let (before_root, count) = with_count(before::interpolation_change);
    let (after_root, fresh_count) = with_count(after::interpolation_change);
    let (mut patched, mut fresh) = check_equivalent("interpolation_change", before_root, after_root);
    let (count, fresh_count) = (count.get().expect("mounted"), fresh_count.get().expect("mounted"));
    patched.run_in_runtime(|| count.set(7));
    fresh.run_in_runtime(|| fresh_count.set(7));
    patched.reconcile(FrameId(3));
    fresh.reconcile(FrameId(2));
    assert_same_scene(&patched, &fresh, "interpolation_change after signal write");
}

#[test]
fn comment_only_edit_is_a_no_op() {
    assert_eq!(diff_case("comment_only"), Ok(Vec::new()));
}

#[test]
fn structural_and_logic_edits_fall_back_to_rebuild() {
    for case in [
        "add_child",
        "remove_child",
        "tag_change",
        "control_flow",
        "logic_outside_view",
        "composite_call_change",
    ] {
        assert!(diff_case(case).is_err(), "case `{case}` must need a build");
    }
}

/// The fallback fixtures are real code: both sides mount, and every rebuild-class edit really
/// changes the rendered scene (so an edit could not have stood in for the build), while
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
