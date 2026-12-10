//! [`Presence`] (`AnimatePresence`): keyed children that stay mounted while their `.exiting(...)`
//! animations play, plus the `.entering(...)` / `.exiting(...)` modifiers.

use core::hash::Hash;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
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
use super::resource::update_presence_motion;
use super::state::{EntryCx, EntryShared, RootSnapshot};
use crate::table::{write_animations, write_starting_pose};

/// How [`Presence`] sequences exiting and entering children.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PresenceMode {
    /// Exiting and entering children animate at the same time, both in the layout flow.
    #[default]
    Sync,
    /// New children mount only after every exiting child has finished its exit.
    Wait,
    /// Exiting children leave the layout flow at once (absolutely positioned at their last
    /// laid-out rect relative to the `Presence`'s parent) so siblings reflow while they exit.
    /// On Web the parent must be a positioned container (`position: relative`), as for any
    /// absolutely positioned child.
    PopLayout,
}

type ReadKeys<K> = Box<dyn FnMut(&mut Vec<K>)>;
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
            read_keys: Box::new(move |out| {
                if when.get() {
                    out.push(true);
                }
            }),
            render: Box::new(move |_, _| AnyView::new(view())),
        }
    }

    /// Also mounts `fallback()` while `when` is `false` (the two exit and enter like any keys).
    pub fn fallback<V: View + 'static>(self, fallback: impl Fn() -> V + 'static) -> Self {
        let Self { mode, mut read_keys, render } = self;
        Self {
            mode,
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
    /// Mounts `render(&key)`; a new key exits the previous child and enters a new one.
    pub fn match_key<M, V: View + 'static>(
        mode: PresenceMode,
        key: impl IntoProp<K, M>,
        render: impl Fn(&K) -> V + 'static,
    ) -> Self {
        let key = key.into_prop();
        Self {
            mode,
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
        Self {
            mode,
            read_keys: Box::new(move |out| {
                let mut buf = cur.borrow_mut();
                buf.clear();
                items.with(|v| {
                    for item in v {
                        let key = key_fn(item);
                        if !out.contains(&key) {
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
    /// Key of the present child this exiting child follows (`None`: first).
    anchor: Option<K>,
}

struct Core<K: 'static> {
    mode: PresenceMode,
    parent: NodeId,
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
            if present {
                anchor = Some(self.entries[i].key.clone());
            }
        }
        let mut i = 0;
        while i < self.entries.len() {
            let e = &self.entries[i];
            if e.shared.is_exiting() && e.shared.exit_settled() {
                let e = self.entries.remove(i);
                e.shared.forget_all();
                cx.dispose_scope(e.scope);
                cx.regions_mut().free_region_subtree(e.region);
            } else {
                i += 1;
            }
        }
        let waiting = self.mode == PresenceMode::Wait && self.entries.iter().any(|e| e.shared.is_exiting());
        if !waiting {
            self.index.clear();
            self.index.extend(self.entries.iter().map(|e| (e.key.clone(), ())));
            for (i, key) in keys.iter().enumerate() {
                if !self.index.contains_key(key) {
                    self.mount(cx, i, key, render);
                }
            }
        }
        self.reorder(cx, keys);
    }

    fn mount(&mut self, cx: &mut MountCx<'_>, i: usize, key: &K, render: &dyn Fn(usize, &K) -> AnyView) {
        let Some(scope) = create_child_scope(self.scope) else {
            return;
        };
        let region = cx.regions_mut().create_detached_group(self.parent, self.region);
        let shared = EntryShared::new(self.notify.clone());
        provide_context_in_scope(scope, EntryCx(Rc::clone(&shared)));
        let parent = self.parent;
        in_scope(scope, || render(i, key).mount(cx, &mut ChildTarget::region(parent, region)));
        let mut rects = Vec::new();
        if self.mode == PresenceMode::PopLayout {
            self.nodes.clear();
            cx.collect_region_nodes(region, &mut self.nodes);
            for &node in &self.nodes {
                let rect = LocalSignal::new_in_scope(scope, None);
                cx.register_node_rect(node, rect.write_only());
                rects.push((node, rect));
            }
        }
        self.entries.push(Entry { key: key.clone(), scope, region, shared, rects, roots: Vec::new(), anchor: None });
    }

    fn begin_exit(&mut self, cx: &mut MountCx<'_>, i: usize) {
        let parent_rect = self.parent_rect.and_then(|r| r.with_untracked(|r| *r));
        self.nodes.clear();
        cx.collect_region_nodes(self.entries[i].region, &mut self.nodes);
        let e = &mut self.entries[i];
        for &node in &self.nodes {
            let rect = e.rects.iter().find(|(n, _)| *n == node).and_then(|(_, r)| r.with_untracked(|r| *r));
            let pin = rect.zip(parent_rect);
            e.roots.push(RootSnapshot::exit(&mut cx.tx, node, pin));
        }
        e.shared.begin_exit(&mut cx.tx);
    }

    fn reenter(&mut self, cx: &mut MountCx<'_>, i: usize) {
        let e = &mut self.entries[i];
        e.shared.cancel_exit(&mut cx.tx);
        for root in e.roots.drain(..) {
            root.restore(&mut cx.tx);
        }
        e.anchor = None;
    }

    /// Orders present children by `keys`, each exiting child right after its anchor.
    fn reorder(&mut self, cx: &mut MountCx<'_>, keys: &[K]) {
        let mut entries = core::mem::take(&mut self.entries);
        let mut ordered = Vec::with_capacity(entries.len());
        let take_exiting = |anchor: Option<&K>, out: &mut Vec<Entry<K>>, entries: &mut Vec<Entry<K>>| {
            let mut j = 0;
            while j < entries.len() {
                if entries[j].shared.is_exiting() && entries[j].anchor.as_ref() == anchor {
                    out.push(entries.remove(j));
                } else {
                    j += 1;
                }
            }
        };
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
        let parent = target.parent();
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
            parent,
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
        });
    }
}

/// `.entering(...)` / `.exiting(...)` modifier.
pub struct PresenceModifier {
    preset: EnterExitPreset,
    exit: bool,
}

/// `.entering(preset)` modifier (usable in a `ModifierList`).
#[inline]
pub fn entering_modifier(preset: impl Into<EnterExitPreset>) -> PresenceModifier {
    PresenceModifier { preset: preset.into(), exit: false }
}

/// `.exiting(preset)` modifier (usable in a `ModifierList`).
#[inline]
pub fn exiting_modifier(preset: impl Into<EnterExitPreset>) -> PresenceModifier {
    PresenceModifier { preset: preset.into(), exit: true }
}

impl Modifier for PresenceModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let entry = try_use_context::<EntryCx>();
        let spec = self.preset.spec;
        match (&self.preset.motion, self.exit) {
            (PresetMotion::Pose(pose), false) => {
                write_starting_pose(&mut cx.tx, node, Some(*pose));
                update_presence_motion(&mut cx.tx, node, |p| p.enter = Some(spec));
            }
            (PresetMotion::Keyframes(_), false) => {
                if let Some(anim) = self.preset.animation() {
                    write_animations(&mut cx.tx, node, core::slice::from_ref(&anim));
                    if let Some(EntryCx(e)) = &entry {
                        e.register_enter_keyframes(node, anim);
                    }
                }
            }
            (motion, true) => {
                if let PresetMotion::Pose(pose) = motion {
                    let pose = *pose;
                    update_presence_motion(&mut cx.tx, node, |p| p.exit = Some((pose, spec)));
                }
                if let Some(EntryCx(e)) = &entry {
                    e.register_exit(node, self.preset.animation());
                }
            }
        }
        if let Some(EntryCx(e)) = entry {
            on_cleanup(move || e.unregister(node));
        }
    }
}
