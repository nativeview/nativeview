//! Structural headless shell & indicator primitives for [`crate::widgets::sidebar`] (`Root`,
//! `Panel`, `Header`, `Body`, `Footer`, `Group`, `GroupLabel`, `ActiveIndicator`,
//! `HoverIndicator`, `Trigger`, `Content`).

use std::borrow::Cow;

use nativeview_reactive::{Callback, untrack};
use nativeview_store::{NodeId, NodeStore};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, AriaTriState, DebugId, Display, Interaction, Layout, Visibility,
    Visual,
};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View, component, table_fn,
    use_controlled_signal, use_node_ref,
};

use crate::id::use_instance_id;
use crate::pressable::Pressable;
use crate::widgets::glide::{
    self, DEFAULT_GLIDE_FADE_MS, DEFAULT_GLIDE_LEAVE_GRACE_MS, DEFAULT_GLIDE_WARM_WINDOW_MS,
    GlideFit, GlideMotion, GlideSource,
};

use super::context::SidebarContext;
use super::state::{SidebarCollapseBehavior, SidebarMode};

#[inline]
pub(super) fn slot_or_default(slot: OptTextProp, fallback: &'static str) -> OptTextProp {
    match slot {
        OptTextProp::Static(None) => OptTextProp::Static(Some(Cow::Borrowed(fallback))),
        other => other,
    }
}

/// Root provider managing controlled/uncontrolled active item, desktop collapse mode, mobile
/// drawer state, expanded subgroups, and keyboard tree navigation for a compound sidebar.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default)] active: OptTextProp,
    #[prop(optional, strip_option, into)] default_active: Option<String>,
    #[prop(optional, strip_option, into)] on_active_change: Option<Callback<Option<String>>>,
    #[prop(default)] mode: OptProp<SidebarMode>,
    #[prop(default)] default_mode: SidebarMode,
    #[prop(optional, strip_option, into)] on_mode_change: Option<Callback<SidebarMode>>,
    #[prop(default)] mobile_open: OptProp<bool>,
    #[prop(default = false)] default_mobile_open: bool,
    #[prop(optional, strip_option, into)] on_mobile_open_change: Option<Callback<bool>>,
    #[prop(default)] collapse_behavior: Prop<SidebarCollapseBehavior>,
    #[prop(default)] default_expanded: Vec<String>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let active_ctrl = match active {
        OptTextProp::Static(None) => OptProp::Static(None),
        OptTextProp::Static(Some(s)) => {
            let owned = s.into_owned();
            OptProp::Static(Some((!owned.is_empty()).then_some(owned)))
        }
        reactive => {
            let copy = reactive.into_copy();
            OptProp::Derived(Box::new(move || {
                Some(copy.get().map(Cow::into_owned).filter(|s| !s.is_empty()))
            }))
        }
    };
    let active_sig = use_controlled_signal(active_ctrl, default_active, on_active_change);
    let mode_sig = use_controlled_signal(mode, default_mode, on_mode_change);
    let mobile_open_sig =
        use_controlled_signal(mobile_open, default_mobile_open, on_mobile_open_change);

    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-sidebar", explicit_id.as_deref());
    let panel_id = format!("{base_id}-panel");
    let root_node = use_node_ref();
    let body_node = use_node_ref();
    let nv_copy = nv_style.into_copy();

    SidebarContext::provide(
        active_sig,
        mode_sig,
        mobile_open_sig,
        collapse_behavior.into_copy(),
        direction.into_copy(),
        default_expanded,
        panel_id,
        root_node,
        body_node,
    );

    let mut node = Node::new()
        .node_ref(root_node)
        .debug_id(base_id)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-root"))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Semantic navigation sidebar panel landmark (`role="navigation"`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Panel(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = SidebarContext::try_use();
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-panel"))
        .aria(
            AriaProps::new()
                .role(AriaRole::Navigation)
                .label(accessibility_label),
        )
        .class(class)
        .with(with);
    if let Some(ref c) = ctx {
        node = node.debug_id(c.panel_id().to_owned());
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Pinned header region at the top of a sidebar [`Panel`] (workspace switcher, search, trigger).
#[component]
pub fn Header(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-header"))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Navigation body establishing the isolated [`glide::Scope`] and roving focus group for all
/// descendant [`super::Item`]s, [`super::Subgroup`]s, [`ActiveIndicator`]s, and
/// [`HoverIndicator`]s.
///
/// Automatically binds `glide::Scope`'s `active` target to
/// [`SidebarContext::resolved_active_anchor`] and forwards [`SidebarContext`]'s `direction`
/// override so edge-aligned indicators mirror cleanly in RTL.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Body(
    #[prop(default = DEFAULT_GLIDE_WARM_WINDOW_MS)] warm_window_ms: u32,
    #[prop(default = DEFAULT_GLIDE_LEAVE_GRACE_MS)] leave_grace_ms: u32,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = SidebarContext::try_use();
    let body_ref = ctx.as_ref().map(SidebarContext::body_node);
    let mut mods = ModifierList::new();
    mods.push(table_fn(|tx, node| {
        tx.edit::<Interaction>(node).roving_focus_group(true);
    }));
    if let Some(node_ref) = body_ref {
        mods.push(node_ref);
    }
    mods.extend_list(with);

    let active_anchor = OptTextProp::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            ctx.as_ref()
                .and_then(SidebarContext::resolved_active_anchor)
                .map(Cow::Owned)
        }
    }));

    let direction = OptProp::Derived(Box::new({
        let dir = ctx.as_ref().map(SidebarContext::direction_prop);
        move || dir.and_then(|d| d.get())
    }));

    let mut scope_b = glide::Scope::builder()
        .active(active_anchor)
        .direction(direction)
        .warm_window_ms(warm_window_ms)
        .leave_grace_ms(leave_grace_ms)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-body"))
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children);

    if let Some(c) = ctx {
        scope_b = scope_b.on_active_change(Callback::new(move |next: Option<String>| {
            if let Some(id) = next {
                c.select(id);
            }
        }));
    }

    scope_b.build()
}

/// Pinned footer region at the bottom of a sidebar [`Panel`] (profile, settings, status).
#[component]
pub fn Footer(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-footer"))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Logical section grouping related sidebar navigation items (`role="group"`).
#[component]
pub fn Group(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-group"))
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(accessibility_label),
        )
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Section label heading inside a [`Group`].
#[component]
pub fn GroupLabel(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-group-label"))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Gliding active-selection indicator projected from [`glide::Indicator`] (`GlideSource::Active`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ActiveIndicator(
    #[prop(default)] fit: Prop<GlideFit>,
    #[prop(default)] motion: Prop<GlideMotion>,
    #[prop(default = DEFAULT_GLIDE_FADE_MS)] fade_ms: u32,
    #[prop(default = 0)] z_index: i32,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    glide::Indicator::builder()
        .source(GlideSource::Active)
        .fit(fit)
        .motion(motion)
        .fade_ms(fade_ms)
        .z_index(z_index)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-active-indicator"))
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .build()
}

/// Gliding hover highlight indicator projected from [`glide::Indicator`]
/// (defaults to [`GlideSource::HoverExcludingActive`] so it glides across non-active items and
/// quietly fades when hovering the already-active item).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn HoverIndicator(
    #[prop(default = GlideSource::HoverExcludingActive)] source: GlideSource,
    #[prop(default)] fit: Prop<GlideFit>,
    #[prop(default)] motion: Prop<GlideMotion>,
    #[prop(default = DEFAULT_GLIDE_FADE_MS)] fade_ms: u32,
    #[prop(default = 0)] z_index: i32,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    glide::Indicator::builder()
        .source(source)
        .fit(fit)
        .motion(motion)
        .fade_ms(fade_ms)
        .z_index(z_index)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-hover-indicator"))
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .build()
}

/// Accessible toggle button wired to [`SidebarContext::toggle`] with `aria-expanded` and
/// `aria-controls`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = SidebarContext::try_use();
    let aria_expanded = OptProp::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            ctx.as_ref().map(|c| {
                if c.is_open() {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                }
            })
        }
    }));
    let aria_controls = ctx
        .as_ref()
        .map(|c| OptTextProp::Static(Some(Cow::Owned(c.panel_id().to_owned()))))
        .unwrap_or_default();

    let mut b = Pressable::builder()
        .disabled(disabled)
        .aria_expanded(aria_expanded)
        .aria_controls(aria_controls)
        .accessibility_label(accessibility_label)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-trigger"))
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);

    if let Some(c) = ctx {
        b = b.on_press(Callback::new(move |()| c.toggle()));
    }

    b.build()
}

/// Main workspace content landmark adjacent to [`Panel`] (`role="main"`).
#[component]
pub fn Content(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "sidebar-content"))
        .aria(
            AriaProps::new()
                .role(AriaRole::Main)
                .orientation(AriaOrientation::Vertical)
                .label(accessibility_label),
        )
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Traps `Tab` / `Shift+Tab` inside a modal mobile sidebar drawer (`root`), wrapping boundary
/// presses back into the drawer's live focusable descendants and returning `true` when focus
/// wrapped (so callers should call `prevent_default` + `stop_propagation`).
pub fn trap_sidebar_drawer_tab(
    store: &NodeStore,
    root: NodeId,
    target: NodeId,
    shift: bool,
) -> bool {
    let mut focusables = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if let Some(lay) = store.try_row::<Layout>(id)
            && lay.display() == Display::None
        {
            continue;
        }
        if let Some(vis) = store.try_row::<Visual>(id)
            && vis.visibility() == Visibility::Hidden
        {
            continue;
        }
        if id != root
            && let Some(inter) = store.try_row::<Interaction>(id)
            && inter.focusable()
            && inter.tab_index().is_none_or(|t| t >= 0)
        {
            focusables.push(id);
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    if focusables.is_empty() {
        return false;
    }
    let cur_pos = focusables.iter().position(|&n| n == target);
    let wrap_idx = match cur_pos {
        Some(0) if shift => Some(focusables.len() - 1),
        Some(idx) if !shift && idx + 1 == focusables.len() => Some(0),
        None => Some(if shift { focusables.len() - 1 } else { 0 }),
        _ => None,
    };
    let Some(next_idx) = wrap_idx else {
        return false;
    };
    let next_node = focusables[next_idx];
    if let Some(id_str) = store
        .try_row::<DebugId>(next_node)
        .map(|d| d.id())
        .filter(|s| !s.is_empty())
    {
        crate::focus::notify_focus_scope(id_str);
    }
    true
}
