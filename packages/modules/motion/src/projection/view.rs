//! `nativeview-view` integration for layout projection (`feature = "view"`): [`LayoutGroup`]
//! namespacing and the modifiers behind `NodeMotionExt::{layout, layout_position,
//! layout_preserve_aspect, layout_id, layout_id_with, layout_spring}`.
//!
//! Each modifier owns one part of the node's [`LayoutProjection`] (mode, shared identity, or
//! spring) and updates only that part, so `.layout().layout_id("card")` combine; disposing the
//! modifier's scope resets its part.

use nativeview_abi::Key64;
use nativeview_physics::SpringSpec;
use nativeview_reactive::{provide_context, try_use_context};
use nativeview_store::{NodeId, Transaction};
use nativeview_view::{table_cleanup, table_effect, Modifier, MountCx};

use super::table::{read_layout_projection, write_layout_projection, LayoutAnimMode, LayoutProjection, SharedElementConfig};

/// Reactive-scope namespace for `layout_id`s.
///
/// [`LayoutGroup::provide`] in a component makes every `.layout_id(id)` created in that scope
/// and its descendants resolve to `group.combine(Key64::of(id))`, so two independent widgets
/// using the same local id (two tab bars with an `"active-pill"`) never exchange elements.
/// Groups nest: an inner group's key combines with the outer one.
///
/// ```rust
/// use nativeview_motion::projection::LayoutGroup;
/// use nativeview_motion::Key64;
///
/// let runtime = nativeview_reactive::ReactiveRuntime::new();
/// runtime.run(|| {
///     assert_eq!(LayoutGroup::resolve("pill"), Key64::of("pill"));
///     LayoutGroup::provide("tabs-a");
///     assert_eq!(LayoutGroup::resolve("pill"), Key64::of("tabs-a").combine(Key64::of("pill")));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutGroup(pub Key64);

impl LayoutGroup {
    /// Opens group `id` in the current reactive scope (nested under any enclosing group).
    pub fn provide(id: &str) {
        let key = Key64::of(id);
        let key = Self::current().map_or(key, |outer| outer.combine(key));
        provide_context(Self(key));
    }

    /// Key of the innermost enclosing group.
    #[inline]
    pub fn current() -> Option<Key64> {
        try_use_context::<Self>().map(|g| g.0)
    }

    /// The shared-element key `.layout_id(local)` resolves to in the current scope.
    #[inline]
    pub fn resolve(local: &str) -> Key64 {
        let key = Key64::of(local);
        Self::current().map_or(key, |g| g.combine(key))
    }
}

/// Which part of a [`LayoutProjection`] a modifier owns.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Mode(LayoutAnimMode),
    Shared(Key64, SharedElementConfig),
    Spring(SpringSpec),
}

impl Part {
    fn apply(self, p: &mut LayoutProjection) {
        match self {
            Self::Mode(m) => p.mode = m,
            Self::Shared(k, cfg) => {
                p.layout_id = k;
                p.shared = cfg;
            }
            Self::Spring(s) => p.spring = Some(s),
        }
    }

    fn clear(self, p: &mut LayoutProjection) {
        match self {
            Self::Mode(_) => p.mode = LayoutAnimMode::None,
            Self::Shared(..) => {
                p.layout_id = Key64(0);
                p.shared = SharedElementConfig::new();
            }
            Self::Spring(_) => p.spring = None,
        }
    }
}

fn update(tx: &mut Transaction<'_>, node: NodeId, f: impl FnOnce(&mut LayoutProjection)) {
    let mut p = read_layout_projection(tx.store(), node).unwrap_or_default();
    let before = p;
    f(&mut p);
    if p != before {
        write_layout_projection(tx, node, Some(p));
    }
}

/// Modifier owning one part of a node's layout projection.
pub struct LayoutProjectionModifier(Part);

impl Modifier for LayoutProjectionModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let part = self.0;
        table_effect((), move |tx, n, _: &()| update(tx, n, |p| part.apply(p))).apply(cx, node);
        table_cleanup(move |tx, n| {
            if tx.store().is_live(n) {
                update(tx, n, |p| part.clear(p));
            }
        })
        .apply(cx, node);
    }
}

/// `.layout()` / `.layout_position()` / `.layout_preserve_aspect()` modifier.
#[inline]
pub fn layout_modifier(mode: LayoutAnimMode) -> LayoutProjectionModifier {
    LayoutProjectionModifier(Part::Mode(mode))
}

/// `.layout_id_with(id, config)` modifier; `id` is namespaced by the enclosing [`LayoutGroup`]
/// when the modifier is created.
#[inline]
pub fn layout_id_modifier(id: &str, config: SharedElementConfig) -> LayoutProjectionModifier {
    LayoutProjectionModifier(Part::Shared(LayoutGroup::resolve(id), config))
}

/// `.layout_spring(spec)` modifier.
#[inline]
pub fn layout_spring_modifier(spec: SpringSpec) -> LayoutProjectionModifier {
    LayoutProjectionModifier(Part::Spring(spec))
}
