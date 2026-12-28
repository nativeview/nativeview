//! What follows edits of the source while the app runs.
//!
//! [`STYLE_EDITS`], [`VALUE_EDITS`], and [`TEMPLATE_EDITS`] say what stands at a place now.
//! Whatever is mounted afterwards has it. What is on screen has to be written again:
//!
//! - A style with an effect (a theme, a signal) asks [`edited_now`] or [`edited_style_now`]. The
//!   effect then runs again after each edit.
//! - A style without one was applied once. [`follow_later`] keeps it with its node, and the first
//!   edit of one of its places gives it an effect. Nothing is reactive because it could be edited.
//! - The values and the text of an element are kept with its node too ([`ShownOps`]), and follow the
//!   same way.
//! - Live templates are diffed against the previous snapshot so only places whose [`LiveTemplate`]
//!   actually changed (or reverted) advance their revision counter.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use nativeview_codec::NvDecode;
use nativeview_reactive::{
    LocalSignal, ScopeId, create_effect_with_payload_in_scope, in_scope, provide_context_in_scope,
    try_use_context, untrack,
};
use nativeview_store::NodeId;
use nativeview_store::origins::{Edited, Edits, Place, StyleWrite, Writer, writer};
use nativeview_style::{STYLE_EDITS, StyleCode, StyleOverrideMask, StyleSpec, TypedStyle};
use nativeview_style_live::{Code, Edit, LiveTemplate};

use super::WrittenBy;
use crate::context::{MountCx, with_mount_cx};
use crate::node::{FastOp, SharedOp, apply_reactive_style_cx, write_text};
use crate::theme::{ThemeScope, style_cache, with_theme_and_env};

/// The values of elements and the texts that were edited since the app was built.
static VALUE_EDITS: Edits<Code> = Edits::new();

/// Replacement structural templates for `view!` sites edited since the app was built.
pub(crate) static TEMPLATE_EDITS: Edits<LiveTemplate> = Edits::new();

/// Previous template snapshot with per-place revision counters so unchanged templates do not
/// trigger spurious reconciles when unrelated edits arrive.
struct TemplateEntry {
    file: String,
    line: u32,
    column: u32,
    template: LiveTemplate,
    revision: u64,
}

static TEMPLATE_SNAPSHOT: RwLock<Vec<TemplateEntry>> = RwLock::new(Vec::new());
static TEMPLATE_REV: AtomicU64 = AtomicU64::new(0);

/// How often edits were received. They belong to the process, and each surface compares this with what
/// it has seen.
static RECEIVED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn edits_so_far() -> u64 {
    RECEIVED.load(Ordering::Acquire)
}

/// Returns the edited [`LiveTemplate`] standing at `place`, if any.
pub fn template_at(place: Place) -> Option<LiveTemplate> {
    TEMPLATE_EDITS.at(place)
}

/// Returns the per-place template revision for `place` (`0` when not edited).
///
/// Advances only when the [`LiveTemplate`] at `place` changes relative to the previous
/// `receive_edits` snapshot; returns `0` again when reverted back to the built template.
pub fn template_revision(place: Place) -> u64 {
    if !TEMPLATE_EDITS.any() {
        return 0;
    }
    let snap = TEMPLATE_SNAPSHOT
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    snap.iter()
        .find(|e| {
            e.line == place.line()
                && e.column == place.column()
                && is_same_file(&e.file, place.file())
        })
        .map_or(0, |e| e.revision)
}

use nativeview_abi::hot_patch::is_same_file;

fn update_template_edits(next_templates: Vec<Edited<LiveTemplate>>) {
    let mut snap = TEMPLATE_SNAPSHOT
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    let mut next_snap = Vec::with_capacity(next_templates.len());
    for edit in &next_templates {
        let existing_rev = snap
            .iter()
            .find(|prev| {
                prev.line == edit.line
                    && prev.column == edit.column
                    && is_same_file(&prev.file, &edit.file)
                    && prev.template == edit.code
            })
            .map(|prev| prev.revision);
        let revision =
            existing_rev.unwrap_or_else(|| TEMPLATE_REV.fetch_add(1, Ordering::AcqRel) + 1);
        next_snap.push(TemplateEntry {
            file: edit.file.clone(),
            line: edit.line,
            column: edit.column,
            template: edit.code.clone(),
            revision,
        });
    }
    *snap = next_snap;
    TEMPLATE_EDITS.set(next_templates);
}

/// Changes with every edit, for the effects of a surface.
#[derive(Clone, Copy)]
struct EditCount(LocalSignal<u32>);

impl EditCount {
    /// The one of the current surface.
    fn get() -> Self {
        try_use_context().unwrap_or_else(|| {
            let count = Self(LocalSignal::new_in_scope(ScopeId::ROOT, 0));
            provide_context_in_scope(ScopeId::ROOT, count);
            count
        })
    }
}

/// Reads the edits of a `HotPatchMsg::SourceEdits` and makes them current. When one of them cannot be
/// carried out, all stay as they were.
pub(crate) fn receive_edits(edits: &[u8]) -> Result<(), String> {
    let edits: Vec<Edit> = NvDecode::decode_exact(edits).map_err(|e| e.to_string())?;
    let (mut styles, mut values, mut templates) = (Vec::new(), Vec::new(), Vec::new());
    for Edit {
        file,
        line,
        column,
        code,
    } in edits
    {
        code.check()
            .map_err(|why| format!("{file}:{line}:{column}: {why}"))?;
        match code {
            Code::Style(program) => {
                let code: StyleCode = Arc::new(move |style, theme, env| {
                    let before = style.clone();
                    // All of it was tried. What still fails depends on a value of the theme.
                    program.apply(style, theme, env).unwrap_or(before)
                });
                styles.push(Edited {
                    file,
                    line,
                    column,
                    code,
                });
            }
            Code::Template(tpl) => {
                // `code.check()` above already validated `tpl.check_structure()`.
                templates.push(Edited {
                    file,
                    line,
                    column,
                    code: tpl,
                });
            }
            Code::Value(_) | Code::Text(_) => {
                values.push(Edited {
                    file,
                    line,
                    column,
                    code,
                });
            }
        }
    }
    STYLE_EDITS.set(styles);
    VALUE_EDITS.set(values);
    update_template_edits(templates);
    RECEIVED.fetch_add(1, Ordering::Release);
    Ok(())
}

// Styles

/// Makes the current effect run again after each edit. Whether a style is edited now.
pub(crate) fn watch_edits() -> bool {
    EditCount::get().0.with(|_| ());
    STYLE_EDITS.any()
}

/// `spec` with what stands at its places now, when something there is edited. For effects.
pub(crate) fn edited_now(spec: &StyleSpec, theme_scope: Option<&ThemeScope>) -> Option<TypedStyle> {
    if !watch_edits() {
        return None;
    }
    let cache = style_cache(theme_scope);
    with_theme_and_env(theme_scope, |theme, env| {
        spec.edited(&cache.borrow(), theme, env)
    })
}

/// `style` with what stands at its places now, when something there is edited. For effects.
pub(crate) fn edited_style_now(style: &TypedStyle) -> Option<TypedStyle> {
    if !watch_edits() || !is_style_edited(style.writes()) {
        return None;
    }
    with_theme_and_env(try_use_context::<ThemeScope>().as_ref(), |theme, env| {
        style.edited(theme, env)
    })
}

fn is_style_edited(writes: &[StyleWrite]) -> bool {
    writes
        .iter()
        .any(|write| STYLE_EDITS.is_edited(write.place))
}

/// `node` shows `spec`, which was applied once in `scope`.
pub(crate) fn follow_later(cx: &mut MountCx<'_>, node: NodeId, scope: ScopeId, spec: StyleSpec) {
    if STYLE_EDITS.any() && is_style_edited(cx.tx.store().style_writes(node)) {
        follow(node, scope, spec);
    } else if let Some(trace) = cx.component_trace.as_deref_mut() {
        trace.applied_once.insert(node, spec);
    }
}

/// Lets the current surface show the edits, when there are new ones: what follows them already, and
/// the nodes that show an edited place for the first time.
pub(crate) fn follow_edits(cx: &mut MountCx<'_>) {
    let Some(trace) = cx.component_trace.as_deref_mut() else {
        return;
    };
    if !trace.has_new_edits() {
        return;
    }
    trace.seen_edits = edits_so_far();
    in_scope(ScopeId::ROOT, || {
        let EditCount(count) = EditCount::get();
        count.set(count.with_untracked(|n| n.wrapping_add(1)));
    });
    let store = cx.tx.store();
    let styled = trace.applied_once.iter().map(|(node, _)| node);
    let styled: Vec<NodeId> = styled
        .filter(|&node| is_style_edited(store.style_writes(node)))
        .collect();
    let valued = trace
        .shown_ops
        .iter()
        .filter(|(_, shown)| shown.0.iter().any(is_edited));
    let valued: Vec<NodeId> = valued.map(|(node, _)| node).collect();
    for node in styled {
        if let (Some(spec), Some(&scope)) =
            (trace.applied_once.remove(node), cx.node_scopes.get(node))
        {
            in_scope(scope, || follow(node, scope, spec));
        }
    }
    for node in valued {
        if let (Some(shown), Some(&scope)) =
            (trace.shown_ops.remove(node), cx.node_scopes.get(node))
        {
            in_scope(scope, || shown.follow(node, scope));
        }
    }
}

/// `node` shows `spec` with every edit from now on.
fn follow(node: NodeId, scope: ScopeId, spec: StyleSpec) {
    let mut shown: Option<TypedStyle> = None;
    let mut shown_overrides: Option<StyleOverrideMask> = None;
    create_effect_with_payload_in_scope(scope, move |payload| {
        watch_edits();
        let theme_scope = try_use_context::<ThemeScope>();
        let (built, edited) = with_theme_and_env(theme_scope.as_ref(), |theme, env| {
            let built = spec.resolve(theme, env);
            let edited = built.edited(theme, env);
            (built, edited)
        });
        let _ = with_mount_cx(payload, |cx| {
            if shown.is_none() {
                // What was applied once.
                shown = Some(built.clone());
                shown_overrides = cx.style_overrides(node).copied();
            }
            let next = edited.as_ref().unwrap_or(&built);
            apply_reactive_style_cx(cx, node, Some(next), &mut shown, &mut shown_overrides);
        });
    });
}

// Values and texts

/// What stands now where the current writer stands, when that was edited.
pub(super) fn code_now() -> Option<Code> {
    if !VALUE_EDITS.any() {
        return None;
    }
    match writer() {
        Writer::At(place) | Writer::Edited(place) => VALUE_EDITS.at(place),
        _ => None,
    }
}

/// The value of the current writer, when it was edited.
pub(super) fn edited_value<T: 'static>() -> Option<T> {
    match code_now()? {
        // Of the same kind as what the compiler accepted here (`nativeview_edit::live_edits`).
        Code::Value(program) => program.value().ok(),
        Code::Style(_) | Code::Text(_) | Code::Template(_) => None,
    }
}

/// The values that a node was given as an element, and its text, in the order of the source.
#[derive(Default)]
pub(crate) struct ShownOps(Vec<SharedOp>);

impl core::fmt::Debug for ShownOps {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().filter_map(place_of))
            .finish()
    }
}

fn place_of(op: &SharedOp) -> Option<Place> {
    WrittenBy::place(op.written_by())
}

/// Whether something else stands now where `op` was written.
fn is_edited(op: &SharedOp) -> bool {
    place_of(op).is_some_and(|place| VALUE_EDITS.is_edited(place))
}

impl ShownOps {
    /// The text of an element that has nothing else.
    pub(crate) fn of_text(text: &'static str) -> Self {
        Self(vec![FastOp::static_str(text, write_text).of_writer()])
    }

    pub(crate) fn push(&mut self, op: &SharedOp) {
        self.0.push(op.clone());
    }

    /// Gives these to `node`.
    pub(crate) fn apply(&self, cx: &mut MountCx<'_>, node: NodeId) {
        self.0.iter().for_each(|op| op.apply(&mut cx.tx, node));
    }

    /// `node`, which was mounted in `scope`, has these.
    pub(crate) fn follow_later(self, cx: &mut MountCx<'_>, node: NodeId, scope: ScopeId) {
        if self.0.iter().any(is_edited) {
            self.follow(node, scope);
        } else if !self.0.is_empty()
            && let Some(trace) = cx.component_trace.as_deref_mut()
        {
            trace.shown_ops.insert(node, self);
        }
    }

    /// `node` shows every edit of these from now on.
    fn follow(self, node: NodeId, scope: ScopeId) {
        let mut ops: Vec<(SharedOp, bool)> = self.0.into_iter().map(|op| (op, false)).collect();
        create_effect_with_payload_in_scope(scope, move |payload| {
            watch_edits();
            // A value that depends on a signal has its own effect for that.
            let _ = with_mount_cx(payload, |cx| {
                untrack(|| {
                    for (op, was_edited) in &mut ops {
                        let is_edited = is_edited(op);
                        if (core::mem::replace(was_edited, is_edited) || is_edited)
                            && !cx.scope_is_faulted()
                        {
                            op.apply_edited(&mut cx.tx, node);
                        }
                    }
                })
            });
        });
    }
}
