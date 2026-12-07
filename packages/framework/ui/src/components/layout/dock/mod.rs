//! Accessible recursive docking layout ([`DockLayout`]) and reactive controller ([`DockHandle`],
//! [`use_dock_state`]) supporting arbitrarily nested horizontal/vertical resizable splits,
//! multi-tabbed panel groups, tab close/reorder, group maximize/restore without sibling teardown,
//! geometric drop-zone hit-testing, and zero-serde binary layout persistence.

mod codec;
mod ops;
pub mod state;
mod view;

pub use state::{
    hit_test_drop_zone, DockAction, DockGroupId, DockNode, DockPanel, DockSplitId, DockTreeState,
    DockZone, MAX_DOCK_DEPTH, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO,
};

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_codec::CodecError;
use nativeview_reactive::{batch, untrack, Callback, LocalSignal, Memo, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Overflow;
use nativeview_view::{
    component, AnyView, Match, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::components::interactive::use_instance_id;
use crate::theme::use_theme;

use view::{render_node, DockRenderCtx};

/// Copyable reactive handle owning a [`DockTreeState<K>`] with fine-grained revision signals
/// (`structure_rev`, `ratio_rev`, `tab_rev`, `maximize_rev`) so divider drags, tab switches, and
/// group maximize/restore never remount sibling panels.
pub struct DockHandle<K: Clone + Eq + 'static> {
    state: LocalSignal<Rc<RefCell<DockTreeState<K>>>>,
    structure_rev: Signal<u64>,
    ratio_rev: Signal<u64>,
    tab_rev: Signal<u64>,
    maximize_rev: Signal<u64>,
}

impl<K: Clone + Eq + 'static> Copy for DockHandle<K> {}

impl<K: Clone + Eq + 'static> Clone for DockHandle<K> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

/// Allocates a scope-owned [`DockHandle<K>`] initialized from `initial`.
pub fn use_dock_state<K: Clone + Eq + 'static>(initial: DockTreeState<K>) -> DockHandle<K> {
    DockHandle {
        state: LocalSignal::new(Rc::new(RefCell::new(initial))),
        structure_rev: Signal::new(0),
        ratio_rev: Signal::new(0),
        tab_rev: Signal::new(0),
        maximize_rev: Signal::new(0),
    }
}

impl<K: Clone + Eq + 'static> DockHandle<K> {
    #[inline]
    fn with_state<Out>(&self, f: impl FnOnce(&DockTreeState<K>) -> Out) -> Out {
        let rc = self.state.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        f(&borrowed)
    }

    #[inline]
    fn with_state_mut<Out>(&self, f: impl FnOnce(&mut DockTreeState<K>) -> Out) -> Out {
        let rc = self.state.with_untracked(Rc::clone);
        let mut borrowed = rc.borrow_mut();
        f(&mut borrowed)
    }

    fn bump_structure(&self) {
        self.structure_rev
            .set(self.structure_rev.peek().wrapping_add(1));
    }

    fn bump_ratio(&self) {
        self.ratio_rev.set(self.ratio_rev.peek().wrapping_add(1));
    }

    fn bump_tab(&self) {
        self.tab_rev.set(self.tab_rev.peek().wrapping_add(1));
    }

    fn bump_maximize(&self) {
        self.maximize_rev
            .set(self.maximize_rev.peek().wrapping_add(1));
    }

    /// Revision signal bumped on structural mutations (split/merge/add/move/close/replace).
    #[inline]
    pub fn structure_rev_signal(&self) -> Signal<u64> {
        self.structure_rev
    }

    /// Revision signal bumped on split divider ratio updates.
    #[inline]
    pub fn ratio_rev_signal(&self) -> Signal<u64> {
        self.ratio_rev
    }

    /// Revision signal bumped on active-tab changes.
    #[inline]
    pub fn tab_rev_signal(&self) -> Signal<u64> {
        self.tab_rev
    }

    /// Revision signal bumped on group maximize/restore toggles (zero panel teardown).
    #[inline]
    pub fn maximize_rev_signal(&self) -> Signal<u64> {
        self.maximize_rev
    }

    /// Returns a cloned snapshot of the current [`DockTreeState<K>`].
    pub fn snapshot(&self) -> DockTreeState<K> {
        self.with_state(Clone::clone)
    }

    /// Replaces the entire layout tree cleanly (e.g. after [`DockTreeState::decode_binary`]).
    pub fn replace_layout(&self, next: DockTreeState<K>) {
        self.with_state_mut(|s| *s = next);
        self.bump_structure();
    }

    /// Returns the total number of tab groups.
    pub fn group_count(&self) -> usize {
        self.with_state(DockTreeState::group_count)
    }

    /// Returns the total number of docked panels.
    pub fn panel_count(&self) -> usize {
        self.with_state(DockTreeState::panel_count)
    }

    /// Returns the currently maximized group, if any.
    pub fn maximized_group(&self) -> Option<DockGroupId> {
        self.with_state(DockTreeState::maximized_group)
    }

    /// Returns the active panel id of `group_id`.
    pub fn active_panel(&self, group_id: DockGroupId) -> Option<K> {
        self.with_state(|s| s.active_panel(group_id).cloned())
    }

    pub(super) fn active_tab_index(&self, group_id: DockGroupId) -> usize {
        self.with_state(|s| s.group(group_id).map(|(_, active)| active).unwrap_or(0))
    }

    /// Returns the ratio of `split_id`.
    pub fn split_ratio(&self, split_id: DockSplitId) -> Option<f32> {
        self.with_state(|s| s.split_ratio(split_id))
    }

    /// Selects tab `index` inside `group_id`, bumping only `tab_rev`.
    pub fn select_tab(&self, group_id: DockGroupId, index: usize) -> bool {
        let changed = self.with_state_mut(|s| s.select_tab(group_id, index));
        if changed {
            self.bump_tab();
        }
        changed
    }

    /// Activates the tab owning `panel_id`, bumping only `tab_rev`.
    pub fn activate_panel(&self, panel_id: &K) -> bool {
        let changed = self.with_state_mut(|s| s.activate_panel(panel_id));
        if changed {
            self.bump_tab();
        }
        changed
    }

    /// Reorders a tab within `group_id` from `from` to `to`.
    pub fn reorder_tab(&self, group_id: DockGroupId, from: usize, to: usize) -> bool {
        let changed = self.with_state_mut(|s| s.reorder_tab(group_id, from, to));
        if changed {
            self.bump_structure();
        }
        changed
    }

    /// Adds a new unique `panel` into `target_group` at `zone`.
    pub fn add_panel(
        &self,
        target_group: DockGroupId,
        panel: DockPanel<K>,
        zone: DockZone,
    ) -> Option<DockGroupId> {
        let res = self.with_state_mut(|s| s.add_panel(target_group, panel, zone));
        if res.is_some() {
            self.bump_structure();
        }
        res
    }

    /// Moves `panel_id` into `target_group` at `zone`, collapsing any emptied source group.
    pub fn move_panel(&self, panel_id: &K, target_group: DockGroupId, zone: DockZone) -> bool {
        let (changed, max_changed) = self.with_state_mut(|s| {
            let before = s.maximized_group();
            let c = s.move_panel(panel_id, target_group, zone);
            (c, s.maximized_group() != before)
        });
        if changed {
            batch(|| {
                self.bump_structure();
                if max_changed {
                    self.bump_maximize();
                }
            });
        }
        changed
    }

    /// Closes a closable panel, collapsing any emptied group and parent split.
    pub fn close_panel(&self, panel_id: &K) -> bool {
        let (changed, max_changed) = self.with_state_mut(|s| {
            let before = s.maximized_group();
            let c = s.close_panel(panel_id);
            (c, s.maximized_group() != before)
        });
        if changed {
            batch(|| {
                self.bump_structure();
                if max_changed {
                    self.bump_maximize();
                }
            });
        }
        changed
    }

    /// Sets `split_id`'s ratio (clamped), bumping only `ratio_rev` (zero panel remounts).
    pub fn set_split_ratio(&self, split_id: DockSplitId, ratio: f32) -> bool {
        let changed = self.with_state_mut(|s| s.set_split_ratio(split_id, ratio));
        if changed {
            self.bump_ratio();
        }
        changed
    }

    /// Resizes `split_id` by pointer delta `delta_px` inside `container_px`, bumping only `ratio_rev`.
    pub fn resize_split_delta(
        &self,
        split_id: DockSplitId,
        delta_px: f32,
        container_px: f32,
    ) -> bool {
        let changed =
            self.with_state_mut(|s| s.resize_split_delta(split_id, delta_px, container_px));
        if changed {
            self.bump_ratio();
        }
        changed
    }

    /// Toggles maximized state for `group_id`, bumping only `maximize_rev` (zero sibling teardown).
    pub fn toggle_maximize(&self, group_id: DockGroupId) -> bool {
        let changed = self.with_state_mut(|s| s.toggle_maximize(group_id));
        if changed {
            self.bump_maximize();
        }
        changed
    }
}

impl<K: AsRef<str> + Clone + Eq + 'static> DockHandle<K> {
    /// Serializes the current dock layout into a deterministic binary snapshot.
    pub fn encode_binary(&self) -> Result<Vec<u8>, CodecError> {
        self.with_state(DockTreeState::encode_binary)
    }
}

/// Callback rendering the body view of a docked panel identified by `K`.
pub type DockPanelRenderer<K> = Callback<K, AnyView>;

/// Recursive IDE-style docking workspace rendering arbitrarily nested horizontal/vertical
/// resizable split panes and accessible tabbed panel groups (`tablist`/`tab`/`tabpanel` +
/// `separator` dividers + close & maximize controls).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DockLayout<K: Clone + Eq + 'static>(
    dock: DockHandle<K>,
    #[prop(into)] render_panel: DockPanelRenderer<K>,
    #[prop(default = 6.0f32)] divider_size: Prop<f32>,
    #[prop(default = 0.05f32)] keyboard_step_ratio: Prop<f32>,
    #[prop(optional, strip_option, into)] on_action: Option<Callback<DockAction<K>>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let divider_size = divider_size.into_copy();
    let keyboard_step_ratio = keyboard_step_ratio.into_copy();
    let nv_style = nv_style.into_copy();
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-dock", tid_str.as_deref());

    let ctx = DockRenderCtx {
        dock,
        render_panel,
        divider_size,
        keyboard_step_ratio,
        on_action,
    };

    let structure_memo = Memo::new(move || dock.structure_rev_signal().get());
    let base_for_tree = base_id.clone();

    Node::new()
        .debug_id(base_id.clone())
        .test_id(base_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .height_pct(100.0)
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.base)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(Match::new(structure_memo, move |_: &u64| {
            let snap = ctx.dock.snapshot();
            match snap.root() {
                Some(root) => render_node(ctx, &base_for_tree, root, 0),
                None => AnyView::empty(),
            }
        }))
}
