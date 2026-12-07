//! Interruptible 4-axis `(x, y, width, height)` layout-rect glide/morph for [`crate::MotionDriver`]
//! on in-tree anchored nodes (`Responsive::has_anchor_target()`), with velocity-preserving spring
//! interruption, independent per-axis retargeting, scroll-only synchronous shifting, effective
//! visibility gating, `prefers-reduced-motion`, and lockstep descendant translation.

use nativeview_abi::hash::{HashMap, HashSet};
use nativeview_engine::LayoutRect;
use nativeview_motion::{
    resolve_transition_for, EasingCurve, Motion, MotionPreference, SpringSpec, SpringState,
    TimedTransition, TransitionProperty, TransitionSpec, Transitions,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    is_closed_overlay, Display, Layout, Overlay, Position, Responsive, Transform,
};

const RECT_PROPS: [TransitionProperty; 4] = [
    TransitionProperty::Inset,
    TransitionProperty::Inset,
    TransitionProperty::Width,
    TransitionProperty::Height,
];

#[derive(Debug, Clone, Copy)]
enum RectAxisAnim {
    Timed(TimedTransition),
    Spring {
        spec: SpringSpec,
        state: SpringState,
        delay_rem_s: f32,
        reduced_instant: bool,
    },
}

impl RectAxisAnim {
    fn from_spec(from: f32, to: f32, spec: &TransitionSpec, pref: MotionPreference) -> Option<Self> {
        if pref.is_reduced() && spec.reduced_motion_instant {
            return None;
        }
        match spec.easing {
            EasingCurve::Spring(spring) => {
                let mut state = SpringState::new(from, to);
                let delay_rem_s = spec.delay_ms.0 as f32 / 1000.0;
                if delay_rem_s <= 0.0 && state.is_settled(&spring) {
                    return None;
                }
                state.value = from;
                Some(Self::Spring {
                    spec: spring,
                    state,
                    delay_rem_s,
                    reduced_instant: spec.reduced_motion_instant,
                })
            }
            _ => {
                let mut t = TimedTransition::new(from, to, spec);
                (!t.step(0.0, pref)).then_some(Self::Timed(t))
            }
        }
    }

    fn retarget(
        existing: Option<Self>,
        from: f32,
        to: f32,
        spec: &TransitionSpec,
        pref: MotionPreference,
    ) -> Option<Self> {
        if pref.is_reduced() && spec.reduced_motion_instant {
            return None;
        }
        if let (Some(Self::Spring { mut state, .. }), EasingCurve::Spring(spring)) =
            (existing, spec.easing)
        {
            state.retarget(to);
            let delay_rem_s = spec.delay_ms.0 as f32 / 1000.0;
            if delay_rem_s <= 0.0 && state.is_settled(&spring) {
                return None;
            }
            return Some(Self::Spring {
                spec: spring,
                state,
                delay_rem_s,
                reduced_instant: spec.reduced_motion_instant,
            });
        }
        Self::from_spec(from, to, spec, pref)
    }

    #[inline]
    fn value(&self) -> f32 {
        match *self {
            Self::Timed(ref t) => t.value,
            Self::Spring { state, .. } => state.value,
        }
    }

    #[inline]
    fn shift_by(&mut self, delta: f32) {
        if !delta.is_finite() || delta == 0.0 {
            return;
        }
        match self {
            Self::Timed(t) => t.shift_by(delta),
            Self::Spring { state, .. } => {
                state.value += delta;
                state.target += delta;
            }
        }
    }

    fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, bool) {
        let before = self.value();
        match self {
            Self::Timed(t) => {
                let settled = t.step(dt_s, pref);
                (settled, settled || t.value.to_bits() != before.to_bits())
            }
            Self::Spring { spec, state, delay_rem_s, reduced_instant } => {
                if pref.is_reduced() && *reduced_instant {
                    state.snap_to_target();
                    return (true, true);
                }
                if dt_s.is_finite() && dt_s > 0.0 {
                    let mut rem = dt_s;
                    if *delay_rem_s > 0.0 {
                        let used = rem.min(*delay_rem_s);
                        *delay_rem_s -= used;
                        rem -= used;
                    }
                    if rem > 0.0 {
                        state.step(spec, rem);
                    }
                }
                let settled = *delay_rem_s <= 0.0 && state.is_settled(spec);
                if settled {
                    state.snap_to_target();
                }
                (settled, settled || state.value.to_bits() != before.to_bits())
            }
        }
    }
}

#[derive(Debug, Clone)]
struct RectNodeState {
    seeded: bool,
    target: [f32; 4],
    axes: [Option<RectAxisAnim>; 4],
    descendants: Vec<(NodeId, LayoutRect)>,
}

impl RectNodeState {
    #[inline]
    fn is_active(&self) -> bool {
        self.axes.iter().any(Option::is_some)
    }

    #[inline]
    fn current_rect(&self) -> LayoutRect {
        LayoutRect {
            x: self.axes[0].map_or(self.target[0], |a| a.value()),
            y: self.axes[1].map_or(self.target[1], |a| a.value()),
            width: self.axes[2].map_or(self.target[2], |a| a.value()).max(0.0),
            height: self.axes[3].map_or(self.target[3], |a| a.value()).max(0.0),
        }
    }

    #[inline]
    fn delta_xy(&self) -> (f32, f32) {
        let cur = self.current_rect();
        (cur.x - self.target[0], cur.y - self.target[1])
    }
}

#[inline]
fn rect_to_arr(r: LayoutRect) -> Option<[f32; 4]> {
    r.is_finite()
        .then_some([r.x, r.y, r.width.max(0.0), r.height.max(0.0)])
}

#[inline]
fn is_in_tree_anchored(store: &NodeStore, id: NodeId) -> bool {
    !store.has::<Overlay>(id)
        && store.try_row::<Responsive>(id).is_some_and(|r| r.has_anchor_target())
}

#[inline]
fn has_non_identity_transform(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Transform>(id).is_some_and(|t| {
        t.translate_x() != 0.0
            || t.translate_y() != 0.0
            || t.scale_x() != 1.0
            || t.scale_y() != 1.0
            || t.rotate_deg() != 0.0
    })
}

/// Manages 4-axis `anchor-fill` layout-rect glides and lockstep descendant translations for
/// [`crate::MotionDriver`].
#[derive(Debug, Clone, Default)]
pub(crate) struct RectGlideStore {
    states: HashMap<NodeId, RectNodeState>,
    overrides: HashMap<NodeId, LayoutRect>,
    pending_dirty: Vec<NodeId>,
    dfs_stack: Vec<(NodeId, bool)>,
    moved_scratch: Vec<NodeId>,
    settled_scratch: Vec<NodeId>,
}

impl RectGlideStore {
    #[inline]
    pub(crate) fn has_active(&self) -> bool {
        !self.overrides.is_empty()
    }

    #[inline]
    pub(crate) fn resolve_rect(&self, node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        self.overrides.get(&node).copied().or(base)
    }

    pub(crate) fn take_dirty(&mut self, out: &mut Vec<NodeId>) {
        if self.pending_dirty.is_empty() {
            return;
        }
        for id in self.pending_dirty.drain(..) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }

    pub(crate) fn untrack(&mut self, id: NodeId) {
        if let Some(st) = self.states.remove(&id) {
            self.clear_node_overrides(id, &st.descendants);
        }
    }

    pub(crate) fn retain_live(&mut self, store: &NodeStore) {
        let mut removed = Vec::new();
        for &id in self.states.keys() {
            if !store.is_live(id) {
                removed.push(id);
            }
        }
        for id in removed {
            self.untrack(id);
        }
    }

    fn clear_node_overrides(&mut self, id: NodeId, descendants: &[(NodeId, LayoutRect)]) {
        if self.overrides.remove(&id).is_some() {
            self.pending_dirty.push(id);
        }
        for &(desc, _) in descendants {
            if self.overrides.remove(&desc).is_some() {
                self.pending_dirty.push(desc);
            }
        }
    }

    fn collect_descendants(
        dfs: &mut Vec<(NodeId, bool)>,
        store: &NodeStore,
        root: NodeId,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        active_gliders: &HashSet<NodeId>,
        out: &mut Vec<(NodeId, LayoutRect)>,
    ) {
        out.clear();
        dfs.clear();
        let root_has_tf = has_non_identity_transform(store, root);
        for &c in store.children(root).iter().rev() {
            dfs.push((c, root_has_tf));
        }
        while let Some((nid, ancestor_tf)) = dfs.pop() {
            if !store.is_live(nid)
                || store.is_inline(nid)
                || store.has::<Overlay>(nid)
                || is_closed_overlay(store, nid)
                || active_gliders.contains(&nid)
            {
                continue;
            }
            let layout = store.try_row::<Layout>(nid);
            let disp = layout.as_ref().map_or(Display::Flex, |l| l.display());
            if disp == Display::None {
                continue;
            }
            let pos = layout.as_ref().map_or(Position::Relative, |l| l.position());
            let fixed_independent = pos == Position::Fixed && !ancestor_tf;
            let anchored_independent =
                store.try_row::<Responsive>(nid).is_some_and(|r| r.has_anchor_target());
            if fixed_independent || anchored_independent {
                continue;
            }
            if disp != Display::Contents
                && let Some(r) = layout_of(nid)
                && rect_to_arr(r).is_some()
            {
                out.push((nid, r));
            }
            let next_tf = ancestor_tf || has_non_identity_transform(store, nid);
            for &c in store.children(nid).iter().rev() {
                dfs.push((c, next_tf));
            }
        }
    }

    fn write_overrides_for(&mut self, id: NodeId) {
        let Some(st) = self.states.get(&id) else {
            return;
        };
        if !st.is_active() {
            return;
        }
        let cur = st.current_rect();
        let (dx, dy) = st.delta_xy();
        self.overrides.insert(id, cur);
        self.pending_dirty.push(id);
        for &(desc, base) in &st.descendants {
            self.overrides.insert(
                desc,
                LayoutRect { x: base.x + dx, y: base.y + dy, width: base.width, height: base.height },
            );
            self.pending_dirty.push(desc);
        }
    }

    /// Reconciles all tracked in-tree anchored nodes after layout (or scroll-only anchor update).
    pub(crate) fn sync_layout(
        &mut self,
        store: &NodeStore,
        tracked: &HashSet<NodeId>,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_only: bool,
        pref: MotionPreference,
    ) {
        // Prune nodes no longer tracked or no longer in-tree anchored.
        let mut stale = Vec::new();
        for &id in self.states.keys() {
            if !tracked.contains(&id) || !store.is_live(id) || !is_in_tree_anchored(store, id) {
                stale.push(id);
            }
        }
        for id in stale {
            self.untrack(id);
        }

        // First pass: update every tracked anchored node's axes & target rect.
        let mut active_gliders = HashSet::default();
        let mut newly_settled = Vec::new();
        for &id in tracked {
            if !store.is_live(id) || !is_in_tree_anchored(store, id) {
                continue;
            }
            let Some(next) = layout_of(id).and_then(rect_to_arr) else {
                if let Some(st) = self.states.get_mut(&id) {
                    let was_active = st.is_active();
                    st.seeded = false;
                    st.axes = [None; 4];
                    if was_active {
                        newly_settled.push(id);
                    }
                }
                continue;
            };
            let specs = store
                .try_row::<Motion>(id)
                .and_then(|m| store.resource::<Transitions>(m.transitions()));
            let st = self.states.entry(id).or_insert_with(|| RectNodeState {
                seeded: false,
                target: next,
                axes: [None; 4],
                descendants: Vec::new(),
            });
            let was_active = st.is_active();
            if !st.seeded {
                st.seeded = true;
                st.target = next;
                st.axes = [None; 4];
                continue;
            }
            let prev = st.target;
            if scroll_only {
                let (dx, dy) = (next[0] - prev[0], next[1] - prev[1]);
                if let Some(ref mut ax) = st.axes[0] {
                    ax.shift_by(dx);
                }
                if let Some(ref mut ay) = st.axes[1] {
                    ay.shift_by(dy);
                }
                st.target = next;
            } else {
                for a in 0..4 {
                    let spec = specs.and_then(|s| resolve_transition_for(s.iter(), RECT_PROPS[a]));
                    match spec {
                        None => st.axes[a] = None,
                        Some(sp) if pref.is_reduced() && sp.reduced_motion_instant => {
                            st.axes[a] = None;
                        }
                        Some(sp) => {
                            if (prev[a] - next[a]).abs() > 1e-4 {
                                let cur_val = st.axes[a].map_or(prev[a], |ax| ax.value());
                                st.axes[a] =
                                    RectAxisAnim::retarget(st.axes[a], cur_val, next[a], &sp, pref);
                            }
                        }
                    }
                }
                st.target = next;
            }
            if st.is_active() {
                active_gliders.insert(id);
            } else if was_active {
                newly_settled.push(id);
            }
        }

        for id in newly_settled {
            if let Some(st) = self.states.get_mut(&id) {
                let descs = std::mem::take(&mut st.descendants);
                self.clear_node_overrides(id, &descs);
            }
        }

        // Second pass: refresh translated descendant caches & write live overrides.
        let mut dfs = std::mem::take(&mut self.dfs_stack);
        let active_ids: Vec<NodeId> = active_gliders.iter().copied().collect();
        for id in active_ids {
            let old_descs = self
                .states
                .get_mut(&id)
                .map(|st| std::mem::take(&mut st.descendants))
                .unwrap_or_default();
            let mut new_descs = Vec::with_capacity(old_descs.len());
            Self::collect_descendants(&mut dfs, store, id, layout_of, &active_gliders, &mut new_descs);
            // Any descendant no longer translated must be cleared & notified.
            for &(old_d, _) in &old_descs {
                if !new_descs.iter().any(|&(d, _)| d == old_d)
                    && self.overrides.remove(&old_d).is_some()
                {
                    self.pending_dirty.push(old_d);
                }
            }
            if let Some(st) = self.states.get_mut(&id) {
                st.descendants = new_descs;
            }
            self.write_overrides_for(id);
        }
        self.dfs_stack = dfs;
    }

    /// Advances all active rect glides by `dt_s` (0 steady-state heap allocations); returns `true`
    /// when any rect changed.
    pub(crate) fn step(&mut self, dt_s: f32, pref: MotionPreference) -> bool {
        if self.overrides.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut settled_ids = std::mem::take(&mut self.settled_scratch);
        let mut moved_ids = std::mem::take(&mut self.moved_scratch);
        settled_ids.clear();
        moved_ids.clear();
        for (&id, st) in &mut self.states {
            if !st.is_active() {
                continue;
            }
            let mut any_moved = false;
            for slot in &mut st.axes {
                if let Some(ax) = slot {
                    let (settled, moved) = ax.step(dt_s, pref);
                    any_moved |= moved;
                    if settled {
                        *slot = None;
                    }
                }
            }
            if any_moved {
                changed = true;
                if st.is_active() {
                    moved_ids.push(id);
                } else {
                    settled_ids.push(id);
                }
            }
        }
        for &id in &moved_ids {
            self.write_overrides_for(id);
        }
        for &id in &settled_ids {
            if let Some(st) = self.states.get_mut(&id) {
                let descs = std::mem::take(&mut st.descendants);
                self.clear_node_overrides(id, &descs);
            }
        }
        self.moved_scratch = moved_ids;
        self.settled_scratch = settled_ids;
        changed
    }
}
