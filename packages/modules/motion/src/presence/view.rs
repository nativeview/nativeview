//! [`Presence`] (`AnimatePresence`): keyed children that stay mounted while their `.exiting(...)`
//! animations play, plus the `.entering(...)` / `.exiting(...)` modifiers.

use core::hash::Hash;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::{HashMap, HashSet};
use nativeview_engine::LayoutRect;
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, in_scope,
    on_cleanup, on_node_cleanup_in_scope, provide_context_in_scope, try_use_context, untrack,
    use_shared_signal, LocalSignal, ScopeId, SharedSignal,
};
use nativeview_store::NodeId;
use nativeview_view::{
    with_mount_cx, AnyView, ChildTarget, IntoProp, Modifier, MountCx, RegionChild, RegionId, View,
};

use super::presets::{EnterExitPreset, PresetMotion};
use super::resource::{read_presence_motion, update_presence_motion};
use crate::{use_visit_decay, MotionPreference, StaggerSpec, VisitDecay};
use super::state::{EntryCx, EntryShared, ExitPresetFn, RootSnapshot};
use crate::table::{write_animations, write_starting_pose};

/// How [`Presence`] sequences exiting and entering children.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PresenceMode {
    /// Exiting and entering children animate at the same time, both in the layout flow.
    #[default]
    Sync,
    /// New children mount only after every exiting child has finished its exit.
    Wait,
    /// Exiting children leave the layout flow at once (pinned at their exact pre-exit,
    /// transform-free border box) so siblings reflow while they exit, including inside static
    /// parents and under arbitrary margin units.
    PopLayout,
}

type ReadKeys<K> = Box<dyn FnMut(&mut Vec<K>)>;
type VisitFor<K> = Box<dyn Fn(&K) -> Option<VisitDecay>>;
type Render<K> = Box<dyn Fn(usize, &K) -> AnyView>;

/// Keyed children with enter/exit animations.
///
/// A child removed from the key set stays mounted, without pointer events and hidden from
/// accessibility, until every `.exiting(...)` node inside it reports its exit as settled (at
/// once when it has none, or under `prefers-reduced-motion` for presets that snap). A key that
/// comes back while its child is still exiting cancels the removal: the same child (with its
/// reactive state) animates back to its entered values from wherever the exit is, keeping spring
/// velocity.
///
/// ```rust
/// use nativeview_motion::{FadeIn, FadeOut, NodeMotionExt, Presence, PresenceMode};
/// use nativeview_reactive::Signal;
/// use nativeview_view::{Node, ReactiveSurface};
///
/// let _store = ReactiveSurface::render_to_store(|| {
///     let open = Signal::new(true);
///     Node::new().child(Presence::show(PresenceMode::Sync, open, || {
///         Node::new().entering(FadeIn::new()).exiting(FadeOut::new())
///     }))
/// });
/// ```
pub struct Presence<K: 'static> {
    mode: PresenceMode,
    variants: Option<(EnterExitPreset, EnterExitPreset)>,
    visit: Option<VisitFor<K>>,
    stagger: StaggerSpec,
    read_keys: ReadKeys<K>,
    render: Render<K>,
}

impl Presence<bool> {
    /// Mounts `view()` while `when` is `true`.
    pub fn show<M, V: View + 'static>(
        mode: PresenceMode,
        when: impl IntoProp<bool, M>,
        view: impl Fn() -> V + 'static,
    ) -> Self {
        let when = when.into_prop();
        Self {
            mode,
            variants: None,
            visit: None,
            stagger: StaggerSpec::default(),
            read_keys: Box::new(move |out| {
                if when.get() {
                    out.push(true);
                }
            }),
            render: Box::new(move |_, _| AnyView::new(view())),
        }
    }

    /// Decays the shown child's intro once per mount. Fallbacks and a
    /// mid-exit reversal of the same mounted child do not count as visits.
    #[must_use]
    pub fn visit_decay(self, surface: impl Into<String>, preference: MotionPreference) -> Self {
        let surface = surface.into();
        self.visit_decay_by(move |shown| shown.then(|| use_visit_decay(&surface, true, preference)))
    }

    /// Also mounts `fallback()` while `when` is `false` (the two exit and enter like any keys).
    pub fn fallback<V: View + 'static>(self, fallback: impl Fn() -> V + 'static) -> Self {
        let Self { mode, mut read_keys, render, variants, visit, stagger } = self;
        Self {
            mode,
            variants,
            visit,
            stagger,
            read_keys: Box::new(move |out| {
                read_keys(out);
                if out.is_empty() {
                    out.push(false);
                }
            }),
            render: Box::new(move |i, &shown| if shown { render(i, &true) } else { AnyView::new(fallback()) }),
        }
    }
}

impl<K: Eq + Hash + Clone + 'static> Presence<K> {
    /// Resolves an optional intro timing once in each newly mounted child's
    /// scope. Keyed routes can use `|key| Some(use_visit_decay(key, true, pref))`.
    #[must_use]
    pub fn visit_decay_by(mut self, visit: impl Fn(&K) -> Option<VisitDecay> + 'static) -> Self {
        self.visit = Some(Box::new(visit));
        self
    }

    /// Default entry and exit presets for each child root. A root's own modifier
    /// overrides that direction without replacing the other default.
    #[must_use]
    pub fn variants(mut self, enter: impl Into<EnterExitPreset>, exit: impl Into<EnterExitPreset>) -> Self {
        self.variants = Some((enter.into(), exit.into()));
        self
    }

    /// Offsets entry and exit presets by each unique child's index at mount.
    #[must_use]
    pub fn stagger_children(mut self, spec: StaggerSpec) -> Self {
        self.stagger = spec;
        self
    }

    /// Mounts `render(&key)`; a new key exits the previous child and enters a new one.
    pub fn match_key<M, V: View + 'static>(
        mode: PresenceMode,
        key: impl IntoProp<K, M>,
        render: impl Fn(&K) -> V + 'static,
    ) -> Self {
        let key = key.into_prop();
        Self {
            mode,
            variants: None,
            visit: None,
            stagger: StaggerSpec::default(),
            read_keys: Box::new(move |out| key.with(|k| out.push(k.clone()))),
            render: Box::new(move |_, k| AnyView::new(render(k))),
        }
    }

    /// Mounts `render(item)` once per unique `key_fn(&item)` (later duplicates are skipped). A
    /// row renders when its key appears; changing data under an unchanged key belongs in the
    /// row's own reactive state.
    pub fn for_keyed<M, T: Clone + 'static, V: View + 'static>(
        mode: PresenceMode,
        items: impl IntoProp<Vec<T>, M>,
        key_fn: impl Fn(&T) -> K + 'static,
        render: impl Fn(T) -> V + 'static,
    ) -> Self {
        let items = items.into_prop();
        let current: Rc<RefCell<Vec<T>>> = Rc::default();
        let cur = Rc::clone(&current);
        let mut seen = HashSet::default();
        Self {
            mode,
            variants: None,
            visit: None,
            stagger: StaggerSpec::default(),
            read_keys: Box::new(move |out| {
                let mut buf = cur.borrow_mut();
                buf.clear();
                seen.clear();
                items.with(|v| {
                    for item in v {
                        let key = key_fn(item);
                        if seen.insert(key.clone()) {
                            out.push(key);
                            buf.push(item.clone());
                        }
                    }
                });
            }),
            render: Box::new(move |i, _| AnyView::new(render(current.borrow()[i].clone()))),
        }
    }
}

struct Entry<K> {
    key: K,
    scope: ScopeId,
    region: RegionId,
    shared: Rc<EntryShared>,
    /// Laid-out rects of the child's roots (`PopLayout` only).
    rects: Vec<(NodeId, LocalSignal<Option<LayoutRect>>)>,
    roots: Vec<RootSnapshot>,
    /// Key of the child this exiting child follows (`None`: first). It may itself be exiting.
    anchor: Option<K>,
}

struct Core<K: 'static> {
    variants: Option<(EnterExitPreset, EnterExitPreset)>,
    visit: Option<VisitFor<K>>,
    stagger: StaggerSpec,
    mode: PresenceMode,
    token_palette: Option<nativeview_store::TokenPaletteId>,
    region: RegionId,
    scope: ScopeId,
    notify: SharedSignal<u32>,
    parent_rect: Option<LocalSignal<Option<LayoutRect>>>,
    entries: Vec<Entry<K>>,
    /// Scratch: the desired keys, then the keys of mounted children.
    index: HashMap<K, ()>,
    nodes: Vec<NodeId>,
}

impl<K: Eq + Hash + Clone + 'static> Core<K> {
    fn reconcile(&mut self, cx: &mut MountCx<'_>, keys: &[K], render: &dyn Fn(usize, &K) -> AnyView) {
        if self.entries.len() == keys.len()
            && self.entries.iter().zip(keys).all(|(e, k)| !e.shared.is_exiting() && e.key == *k)
        {
            if self.mode == PresenceMode::PopLayout {
                for i in 0..self.entries.len() {
                    self.observe_roots(cx, i);
                }
            }
            return;
        }
        self.index.clear();
        self.index.extend(keys.iter().map(|k| (k.clone(), ())));
        let mut anchor: Option<K> = None;
        for i in 0..self.entries.len() {
            let present = self.index.contains_key(&self.entries[i].key);
            match (present, self.entries[i].shared.is_exiting()) {
                (true, true) => self.reenter(cx, i),
                (false, false) => {
                    self.entries[i].anchor = anchor.clone();
                    self.begin_exit(cx, i);
                }
                _ => {}
            }
            // Exiting children anchor too: one exiting after another keeps its place even
            // when the earlier one re-enters.
            anchor = Some(self.entries[i].key.clone());
        }
        let mut i = 0;
        while i < self.entries.len() {
            let e = &self.entries[i];
            if e.shared.is_exiting() && e.shared.exit_settled() {
                let e = self.entries.remove(i);
                // Children that followed it now follow what it followed.
                for other in &mut self.entries {
                    if other.anchor.as_ref() == Some(&e.key) {
                        other.anchor.clone_from(&e.anchor);
                    }
                }
                e.shared.forget_all();
                cx.dispose_scope(e.scope);
                cx.regions_mut().free_region_subtree(e.region);
            } else {
                i += 1;
            }
        }
        self.pin_exiting(cx);
        for i in 0..self.entries.len() {
            if !self.entries[i].shared.is_exiting() {
                self.observe_roots(cx, i);
            }
        }
        let waiting = self.mode == PresenceMode::Wait && self.entries.iter().any(|e| e.shared.is_exiting());
        if !waiting {
            self.index.clear();
            self.index.extend(self.entries.iter().map(|e| (e.key.clone(), ())));
            for (i, key) in keys.iter().enumerate() {
                if !self.index.contains_key(key) {
                    self.mount(cx, i, keys.len(), key, render);
                }
            }
        }
        self.reorder(cx, keys);
    }

    fn mount(&mut self, cx: &mut MountCx<'_>, i: usize, count: usize, key: &K, render: &dyn Fn(usize, &K) -> AnyView) {
        let Some(scope) = create_child_scope(self.scope) else {
            return;
        };
        let region = cx.regions_mut().create_detached_group(self.region);
        let visit = self.visit.as_ref().and_then(|resolve| in_scope(scope, || resolve(key)));
        let shared = EntryShared::new(self.notify.clone(), self.stagger.delay_for(i, count), visit);
        provide_context_in_scope(scope, EntryCx(Rc::clone(&shared)));
        let palette = self.token_palette;
        in_scope(scope, || render(i, key).mount(cx, &mut ChildTarget::region(region, palette)));
        if let Some((enter, exit)) = &self.variants {
            self.nodes.clear();
            cx.collect_region_nodes(region, &mut self.nodes);
            in_scope(scope, || {
                for &node in &self.nodes {
                    let (has_enter, has_exit) = shared.registered(node);
                    if !has_enter && read_presence_motion(cx.tx.store(), node).is_none_or(|p| p.enter.is_none()) {
                        entering_modifier(enter.clone()).apply(cx, node);
                    }
                    if !has_exit {
                        exiting_modifier(exit.clone()).apply(cx, node);
                    }
                }
            });
        }
        self.entries.push(Entry { key: key.clone(), scope, region, shared, rects: Vec::new(), roots: Vec::new(), anchor: None });
        let i = self.entries.len() - 1;
        self.observe_roots(cx, i);
    }

    /// `PopLayout`: observes the laid-out rect of every current root of entry `i` (roots mounted
    /// after the entry, e.g. by a `Show` inside it, are picked up on later reconciles).
    fn observe_roots(&mut self, cx: &mut MountCx<'_>, i: usize) {
        if self.mode != PresenceMode::PopLayout {
            return;
        }
        self.nodes.clear();
        cx.collect_region_nodes(self.entries[i].region, &mut self.nodes);
        let e = &mut self.entries[i];
        for &node in &self.nodes {
            if !e.rects.iter().any(|(n, _)| *n == node) {
                let rect = LocalSignal::new_in_scope(e.scope, None);
                cx.register_node_rect(node, rect.write_only());
                e.rects.push((node, rect));
            }
        }
    }

    fn begin_exit(&mut self, cx: &mut MountCx<'_>, i: usize) {
        self.observe_roots(cx, i);
        self.nodes.clear();
        cx.collect_region_nodes(self.entries[i].region, &mut self.nodes);
        let pop_layout = self.mode == PresenceMode::PopLayout;
        let e = &mut self.entries[i];
        for &node in &self.nodes {
            e.roots.push(RootSnapshot::exit(&mut cx.tx, node, pop_layout));
        }
        e.shared.begin_exit(&mut cx.tx);
    }

    /// `PopLayout`: pins every exiting root whose rect (and the parent's) is known. A root with no
    /// rect yet is pinned once its first layout reports one ([`Self::track_unpinned`] wakes the
    /// reconcile).
    fn pin_exiting(&mut self, cx: &mut MountCx<'_>) {
        let Some(parent) = self.parent_rect.and_then(|r| r.with_untracked(|r| *r)) else {
            return;
        };
        for e in self.entries.iter_mut().filter(|e| e.shared.is_exiting()) {
            for root in e.roots.iter_mut().filter(|r| !r.is_pinned()) {
                let rect = e.rects.iter().find(|(n, _)| *n == root.node()).and_then(|(_, r)| r.with_untracked(|r| *r));
                if let Some(rect) = rect {
                    root.pin(&mut cx.tx, rect, parent);
                }
            }
        }
    }

    /// Subscribes the calling effect to the rects an unpinned exiting root still waits for.
    fn track_unpinned(&self) {
        let Some(parent) = self.parent_rect else {
            return;
        };
        let mut waiting = false;
        for e in self.entries.iter().filter(|e| e.shared.is_exiting()) {
            for root in e.roots.iter().filter(|r| !r.is_pinned()) {
                if let Some((_, rect)) = e.rects.iter().find(|(n, _)| *n == root.node()) {
                    rect.with(|_| ());
                    waiting = true;
                }
            }
        }
        if waiting {
            parent.with(|_| ());
        }
    }

    fn reenter(&mut self, cx: &mut MountCx<'_>, i: usize) {
        let e = &mut self.entries[i];
        e.shared.cancel_exit(&mut cx.tx);
        for root in e.roots.drain(..) {
            root.restore(&mut cx.tx);
        }
        e.anchor = None;
    }

    /// Orders present children by `keys`, each exiting child right after its anchor (and after
    /// the exiting children that follow it in turn).
    fn reorder(&mut self, cx: &mut MountCx<'_>, keys: &[K]) {
        fn take_exiting<K: PartialEq + Clone>(anchor: Option<&K>, out: &mut Vec<Entry<K>>, entries: &mut Vec<Entry<K>>) {
            let mut j = 0;
            while j < entries.len() {
                if entries[j].shared.is_exiting() && entries[j].anchor.as_ref() == anchor {
                    let e = entries.remove(j);
                    let key = e.key.clone();
                    out.push(e);
                    take_exiting(Some(&key), out, entries);
                    j = 0;
                } else {
                    j += 1;
                }
            }
        }
        let mut entries = core::mem::take(&mut self.entries);
        let mut ordered = Vec::with_capacity(entries.len());
        take_exiting(None, &mut ordered, &mut entries);
        for key in keys {
            if let Some(pos) = entries.iter().position(|e| &e.key == key && !e.shared.is_exiting()) {
                ordered.push(entries.remove(pos));
                take_exiting(Some(key), &mut ordered, &mut entries);
            }
        }
        ordered.append(&mut entries);
        let children: Vec<RegionChild> = ordered.iter().map(|e| RegionChild::Group(e.region)).collect();
        cx.regions_mut().replace_group_children(self.region, &children);
        self.entries = ordered;
    }
}

impl<K: Eq + Hash + Clone + 'static> View for Presence<K> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = target.parent(cx);
        let token_palette = target.token_palette();
        let region = target.push_group(cx);
        let scope = current_scope_id();
        let notify = SharedSignal::new(0u32);
        let wake = use_shared_signal(&notify);
        let parent_rect = (self.mode == PresenceMode::PopLayout).then(|| {
            let rect = LocalSignal::new_in_scope(scope, None);
            cx.register_node_rect(parent, rect.write_only());
            on_node_cleanup_in_scope(scope, scope, move |payload, _| {
                let _ = with_mount_cx(payload, |cx| cx.unregister_node_rect(parent, rect.write_only()));
            });
            rect
        });
        let core = Rc::new(RefCell::new(Core {
            mode: self.mode,
            variants: self.variants,
            visit: self.visit,
            stagger: self.stagger,
            token_palette,
            region,
            scope,
            notify,
            parent_rect,
            entries: Vec::new(),
            index: HashMap::default(),
            nodes: Vec::new(),
        }));
        let on_dispose = Rc::clone(&core);
        on_cleanup(move || {
            for e in &on_dispose.borrow().entries {
                e.shared.forget_all();
            }
        });
        let Self { mut read_keys, render, .. } = self;
        let mut keys = Vec::new();
        create_effect_with_payload_in_scope(scope, move |payload| {
            let _ = wake.get();
            keys.clear();
            read_keys(&mut keys);
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| core.borrow_mut().reconcile(cx, &keys, &*render));
            });
            core.borrow().track_unpinned();
        });
    }
}

/// `.entering(...)` / `.exiting(...)` / `.exiting_with(...)` modifier.
pub struct PresenceModifier(PresenceMotionKind);

enum PresenceMotionKind {
    Enter(EnterExitPreset),
    Exit(EnterExitPreset),
    ExitWith(ExitPresetFn),
}

/// `.entering(preset)` modifier (usable in a `ModifierList`).
#[inline]
pub fn entering_modifier(preset: impl Into<EnterExitPreset>) -> PresenceModifier {
    PresenceModifier(PresenceMotionKind::Enter(preset.into()))
}

/// `.exiting(preset)` modifier (usable in a `ModifierList`).
#[inline]
pub fn exiting_modifier(preset: impl Into<EnterExitPreset>) -> PresenceModifier {
    PresenceModifier(PresenceMotionKind::Exit(preset.into()))
}

/// `.exiting_with(build)` modifier (usable in a `ModifierList`): `build` runs each time the exit
/// begins, so the exit can depend on what changed since the node mounted (e.g. which way a
/// counter moved); `None` leaves the node as it is.
#[inline]
pub fn exiting_with_modifier(build: impl Fn() -> Option<EnterExitPreset> + 'static) -> PresenceModifier {
    PresenceModifier(PresenceMotionKind::ExitWith(Rc::new(build)))
}

impl Modifier for PresenceModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        // Pose entries are visible through their resource. Skips and keyframes need a marker.
        let kind = match (try_use_context::<EntryCx>(), self.0) {
            (Some(EntryCx(e)), PresenceMotionKind::Enter(p)) => {
                let mut preset = e.delayed(p);
                if let Some(visit) = e.visit {
                    preset.spec = preset.spec.for_visit(visit);
                    if preset.spec.duration_ms.0 == 0 {
                        e.register_enter(node, None);
                        on_cleanup(move || e.unregister(node));
                        return;
                    }
                }
                PresenceMotionKind::Enter(preset)
            }
            (Some(EntryCx(e)), PresenceMotionKind::Exit(p)) => PresenceMotionKind::Exit(e.delayed(p)),
            (_, kind) => kind,
        };
        let entry = match kind {
            PresenceMotionKind::Enter(preset) => match &preset.motion {
                PresetMotion::Pose(pose) => {
                    write_starting_pose(&mut cx.tx, node, Some(*pose));
                    update_presence_motion(&mut cx.tx, node, |p| p.enter = Some(preset.spec));
                    None
                }
                PresetMotion::Keyframes(_) => preset.animation().and_then(|anim| {
                    write_animations(&mut cx.tx, node, core::slice::from_ref(&anim));
                    let EntryCx(e) = try_use_context::<EntryCx>()?;
                    e.register_enter(node, Some(anim));
                    Some(e)
                }),
            },
            PresenceMotionKind::Exit(preset) => {
                if let Some(pose) = preset.as_pose() {
                    update_presence_motion(&mut cx.tx, node, |p| p.exit = Some((pose, preset.spec)));
                }
                try_use_context::<EntryCx>().map(|EntryCx(e)| {
                    e.register_exit(node, preset.animation());
                    e
                })
            }
            PresenceMotionKind::ExitWith(build) => try_use_context::<EntryCx>().map(|EntryCx(e)| {
                e.register_exit_with(node, build);
                e
            }),
        };
        if let Some(e) = entry {
            on_cleanup(move || e.unregister(node));
        }
    }
}
