//! Web DOM & SSR adapter for `nativeview-motion` ([`MotionWebSystem`]): zero-JS native CSS
//! `transition` compilation with springs expressed as CSS `linear()` easings, `@keyframes`
//! animations, `@starting-style` mount entry poses, scroll-driven animations, and automatic
//! `@media (prefers-reduced-motion:reduce)` handling. [`waapi_value`] plays
//! `nativeview_motion::value` motion values with compiled Web Animations. No script runs per
//! frame.
//!
//! - `Transitions` become a `transition` class. Springs become CSS `linear()` easings sampled from the
//!   closed-form spring, preceded by a `cubic-bezier` declaration for browsers without `linear()`.
//! - `Animations` (`nv.res.animations`) become `@keyframes nv-kf-<hash>` rules plus an `animation`
//!   class. Each channel group interpolates only between the steps that set it, and missing `0%`/`100%`
//!   steps use the node's own value, the same way the native engine evaluates them. Transform
//!   keyframes are always full `translate() scale() rotate()` lists whose unset axes come from the
//!   node's `Transform`, so `rotate(360deg)` spins instead of collapsing to a matrix. Percent
//!   translations (`TranslateUnit::Percent`) are emitted as `%`.
//! - `StartingPose` (`nv.res.starting_pose`) becomes an `@starting-style{.nv-ss-<hash>.nv-ss-<hash>{...}}`
//!   rule, so a newly inserted node renders the pose first and its `transition` animates it to the
//!   authored style.
//! - `@media (prefers-reduced-motion:reduce)` overrides follow each spec: transitions marked
//!   `reduced_motion_instant` snap; keyframe animations follow `ReducedMotionBehavior` (`InstantEnd`
//!   removes the animation unless it is finite and fills forwards, which then jumps to its final pose;
//!   `Pause` sets `animation-play-state:paused`; `FadeOnly` switches to an opacity-only `@keyframes`;
//!   `Keep` plays unchanged).
//!
//! Timed and scroll-driven tracks on one node share aligned animation lists. Without
//! CSS timeline support, the scroll slots are disabled while timed tracks still run.
//!
//! ```rust
//! use nativeview_motion::{EasingCurve, SpringSpec, TransitionProperty, TransitionSpec};
//!
//! let mut css = String::new();
//! nativeview_motion_web::write_transition_entry(
//!     &TransitionSpec::new(TransitionProperty::Opacity, 150).easing(EasingCurve::EaseOut),
//!     &mut css,
//! );
//! assert_eq!(css, "opacity 150ms ease-out");
//!
//! css.clear();
//! nativeview_motion_web::write_easing_css(EasingCurve::Spring(SpringSpec::bouncy()), &mut css);
//! assert!(css.starts_with("linear(0,") && css.ends_with(",1)"));
//!
//! let pose = nativeview_motion::MotionPose::new().opacity(0.0);
//! assert_eq!(nativeview_motion_web::starting_style_decls(&pose).as_deref(), Some("opacity:0;"));
//! ```
//!
//! ## Motion values (`waapi_value`)
//!
//! `nativeview_motion::value` motion values play through Web Animations, with no WASM frame loop.
//!
//! - `compile_waapi_track(&active, &chain)` turns a started animation into `WaapiKeyframePlan` tracks.
//!   Spring and decay stop times come from `sample_spring_waapi_stops` / `sample_decay_waapi_stops`,
//!   and every keyframe value is the same closed-form state native hosts step. A top-level
//!   `with_repeat` becomes a track with WAAPI `iterations` (and `direction: "alternate"` for
//!   `reverse`; a reversed `use_velocity` binding plays explicit forward + backward cycles so its sign
//!   flips); `with_delay`, `with_sequence`, and `with_clamp` fold into the keyframes. Derived
//!   `interpolate` / `interpolate_color` / velocity bindings map every keyframe (`ValueChain`). A
//!   linear `with_timing` gets keyframes exactly where it crosses a clamp bound or an `interpolate`
//!   breakpoint, so the browser's linear interpolation reproduces the mapped curve.
//! - `interrupt_at(&active, current_time_ms / 1000.0)` returns the exact `(value, velocity)` a
//!   running animation shows, so a replacement animation starts from it with its velocity.
//! - On `wasm32`, `install_motion_value_driver(values, root)` plays an arena in the page; install one
//!   arena per surface with that surface's root element. Elements are matched by `data-nv-id`.
//!   Animations launch with `Element.animate(...)`, resting values are held by zero-duration
//!   `fill: forwards` animations (the backend's inline styles stay untouched), and transform channels
//!   merge per group onto native compositor properties (`translate`, `scale`, `rotate`, `transform`,
//!   `perspective`) — falling back to `--nv-mv-*` custom properties only for incompatible dual-infinite
//!   loops. Spring followers of animated sources compile their evolving trajectory into WAAPI
//!   keyframes. Completion callbacks run from the last track's `finish` event.
//!
//! ```rust
//! use nativeview_motion::value::{with_repeat, with_spring, with_timing, Repeat};
//! use nativeview_motion::{EasingCurve, MotionPreference, SpringSpec};
//! use nativeview_motion_web::waapi_value::{
//!     compile_waapi_track, interrupt_at, ValueChain, WaapiDirection, WaapiValue,
//! };
//!
//! let spring = with_spring(120.0, SpringSpec::bouncy()).start(0.0, 0.0, MotionPreference::Full);
//! let plan = compile_waapi_track(&spring, &ValueChain::default());
//! assert_eq!(plan.end, Some(WaapiValue::Scalar(120.0)));
//! assert_eq!(interrupt_at(&spring, 0.1), spring.eval_at(0.1));
//!
//! let pulse = with_repeat(with_timing(1.0, 400, EasingCurve::EaseInOut), Repeat::Infinite, true);
//! let plan = compile_waapi_track(&pulse.start(0.0, 0.0, MotionPreference::Full), &ValueChain::default());
//! assert_eq!(plan.tracks[0].iterations, f64::INFINITY);
//! assert_eq!(plan.tracks[0].direction, WaapiDirection::Alternate);
//! ```

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::css::{format_plugin_class, CssClassNaming};
use nativeview_backend_web::overlay_anchor::write_adjacent_anchor_inset_css;
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_motion::{
    read_presence_motion, resolve_transition_for, Animations, Motion, MotionChannel, ScrollAnimations,
    StartingPose, TransitionProperty, Transitions,
};
use nativeview_store::{NodeId, NodeStore, NvTable, RowPatchView, TableSlot};
use nativeview_tables::tables::{Overlay, Responsive, Transform};
use nativeview_tables::transform::Transform2D;

pub mod backdrop;
mod keyframes;
mod named_scroll;
pub mod presence;
pub mod projection;
mod scroll_anim;
mod transition;
mod transform;
pub mod waapi_value;
#[cfg(target_arch = "wasm32")]
mod waapi_dom;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod keyframes_tests;

pub use keyframes::{
    compile_animations, compile_starting_style, starting_style_decls, CompiledAnimationRule,
};
pub use presence::{plan_presence, PresenceAction, PresenceSegment, WebPresence};
pub use scroll_anim::{
    compile_scroll_animations, compile_scroll_animations_for_transform,
    compile_scroll_animations_with_naming, timeline_eq, CompiledScrollAnimationRule,
};
use scroll_anim::{canonical_f32_bits, has_transform_track};
pub use transition::{
    compile_transitions, compile_transitions_with_naming, properties_css, property_css, write_easing_css,
    write_transition_entry, CompiledTransitionRule,
};
pub(crate) use transition::{compile_transition_decls, legacy_fallback, CachedTransition, REDUCED_MOTION_COND};

/// Memoized rule count before the content-keyed cache is reset.
const MAX_CACHED_RULES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ScrollAnimCacheKey {
    timed: usize,
    naming: u8,
    words: Box<[u32]>,
    authored_tf: Option<[u32; 11]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct AnimationCacheKey {
    scroll: Box<[bool]>,
    naming: u8,
    words: Box<[u32]>,
    authored_tf: Option<[u32; 11]>,
}

#[inline]
const fn naming_tag(naming: CssClassNaming) -> u8 {
    match naming {
        CssClassNaming::Readable => 0,
        CssClassNaming::Compact => 1,
    }
}

#[inline]
fn authored_transform(store: &NodeStore, node: NodeId) -> Option<Transform2D> {
    store.try_row::<Transform>(node).map(Transform2D::from_ref)
}

/// Returns `true` when `anc` establishes a CSS containing block for `position: fixed` (and
/// therefore `position: absolute`) descendants: non-identity `Transform` or active `perspective`,
/// CSS `filter`, `backdrop-filter` / glass plugin, `container-type != Normal`, or virtualized
/// `.nv-sv` scroll containment (`contain: layout style`).
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn establishes_containing_block(store: &NodeStore, anc: NodeId) -> bool {
    if store
        .try_row::<Transform>(anc)
        .is_some_and(|t| Transform2D::from_ref(t).establishes_containing_block())
    {
        return true;
    }
    if store
        .try_row::<nativeview_tables::tables::Visual>(anc)
        .is_some_and(|v| !v.filter().is_none())
        || nativeview_backend_web::table_system::node_has_backdrop_filter(store, anc)
    {
        return true;
    }
    if store
        .try_row::<nativeview_tables::tables::Layout>(anc)
        .is_some_and(|l| l.container_type() != nativeview_tables::tables::ContainerType::Normal)
    {
        return true;
    }
    store
        .try_row::<nativeview_tables::tables::Scroll>(anc)
        .is_some_and(|s| s.virtual_total_height().is_some() || s.virtual_total_width().is_some())
}

#[inline]
fn transform_key(tf: &Transform2D) -> [u32; 11] {
    [
        canonical_f32_bits(tf.translate_x),
        canonical_f32_bits(tf.translate_y),
        canonical_f32_bits(if tf.scale_x.is_finite() { tf.scale_x } else { 1.0 }),
        canonical_f32_bits(if tf.scale_y.is_finite() { tf.scale_y } else { 1.0 }),
        canonical_f32_bits(tf.rotate_deg),
        canonical_f32_bits(tf.skew_x),
        canonical_f32_bits(tf.skew_y),
        canonical_f32_bits(tf.rotate_x),
        canonical_f32_bits(tf.rotate_y),
        canonical_f32_bits(tf.translate_z),
        canonical_f32_bits(tf.perspective),
    ]
}

fn write_scroll_names(out: &mut String, instant: &[bool], reduced: bool) {
    out.push_str("animation-name:");
    for (i, &snap) in instant.iter().enumerate() {
        if i > 0 { out.push(','); }
        if reduced && snap {
            out.push_str("none");
        } else {
            out.push_str(&format!("var(--nv-scroll-name-{i},none)"));
        }
    }
}

/// Memoizes `compile` under `key` in `cache`, resetting it past [`MAX_CACHED_RULES`].
fn memoized<K: std::hash::Hash + Eq, V: Clone>(
    cache: &Mutex<HashMap<K, V>>,
    key: K,
    compile: impl FnOnce() -> V,
) -> V {
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = cache.get(&key) {
        return hit.clone();
    }
    if cache.len() >= MAX_CACHED_RULES {
        cache.clear();
    }
    let value = compile();
    cache.insert(key, value.clone());
    value
}

/// `WebTableSystem` plugin for [`Motion`] (`nv.motion`); presence enter/exit animations run
/// through the Web Animations API ([`presence`]).
///
/// Compiled rules are memoized by the `Transitions` / `ScrollAnimations` / `Animations` resource
/// words (plus the authored transform where keyframes depend on it, and the active
/// [`CssClassNaming`]), so restyling a node never re-samples spring curves (bounded: each cache
/// resets past [`MAX_CACHED_RULES`]).
#[derive(Debug)]
pub struct MotionWebSystem {
    compiled: Mutex<HashMap<Box<[u32]>, Option<CachedTransition>>>,
    compiled_scroll: Mutex<HashMap<ScrollAnimCacheKey, Option<Arc<CompiledScrollAnimationRule>>>>,
    compiled_animations: Mutex<HashMap<AnimationCacheKey, Option<Arc<CompiledAnimationRule>>>>,
    presence: Arc<WebPresence>,
    projection: projection::WebProjection,
}

impl Default for MotionWebSystem {
    fn default() -> Self {
        let projection = projection::WebProjection::default();
        let presence = Arc::new(WebPresence::with_surface_id(projection.id()));
        Self {
            compiled: Mutex::default(),
            compiled_scroll: Mutex::default(),
            compiled_animations: Mutex::default(),
            presence,
            projection,
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for MotionWebSystem {
    fn drop(&mut self) {
        backdrop::dom::reset(self.projection.id());
        named_scroll::dom::reset(self.projection.id());
    }
}

impl MotionWebSystem {
    pub fn new() -> Self {
        nativeview_motion::register_motion_style_hook();
        Self::default()
    }

    /// Returns the shared [`WebPresence`] handle (for tests and diagnostics).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn presence_handle(&self) -> Arc<WebPresence> {
        Arc::clone(&self.presence)
    }

    fn compile_cached_scroll(
        &self, store: &NodeStore, node: Option<NodeId>, naming: CssClassNaming, timed: usize,
    ) -> Option<Arc<CompiledScrollAnimationRule>> {
        let node = node?;
        let row = store.try_row::<Motion>(node)?;
        let scroll_specs = store.resource::<ScrollAnimations>(row.scroll_animations())?;
        let authored_tf = if has_transform_track(scroll_specs) {
            authored_transform(store, node)
        } else {
            None
        };
        let key = ScrollAnimCacheKey {
            timed,
            naming: naming_tag(naming),
            words: scroll_specs.words().into(),
            authored_tf: authored_tf.as_ref().map(transform_key),
        };
        memoized(&self.compiled_scroll, key, || {
            scroll_anim::compile_with_timed_slots(scroll_specs, authored_tf, naming, timed).map(Arc::new)
        })
    }

    fn patch_animations(
        &self, store: &NodeStore, node: Option<NodeId>, naming: CssClassNaming,
        anims: nativeview_motion::AnimationsView<'_>,
    ) -> Option<Arc<CompiledAnimationRule>> {
        let scroll = self.compile_cached_scroll(store, node, naming, anims.len());
        let instant = scroll.as_ref().map_or(&[][..], |r| r.instant.as_slice());
        self.compile_cached_animations(store, node, naming, anims, instant)
    }

    fn compile_cached_animations(
        &self,
        store: &NodeStore,
        node: Option<NodeId>,
        naming: CssClassNaming,
        anims: nativeview_motion::AnimationsView<'_>,
        scroll: &[bool],
    ) -> Option<Arc<CompiledAnimationRule>> {
        let uses_tf = anims.iter().any(|a| {
            MotionChannel::ALL
                .into_iter()
                .any(|ch| ch.is_transform() && a.channel_mask() & ch.bit() != 0)
        });
        let authored_tf = if uses_tf {
            node.and_then(|n| authored_transform(store, n))
        } else {
            None
        }
        .unwrap_or(Transform2D::IDENTITY);
        let key = AnimationCacheKey {
            scroll: scroll.into(),
            naming: naming_tag(naming),
            words: anims.words().into(),
            authored_tf: uses_tf.then(|| transform_key(&authored_tf)),
        };
        memoized(&self.compiled_animations, key, || {
            keyframes::compile_with_scroll(anims, authored_tf, naming, scroll).map(Arc::new)
        })
    }

    /// Configures adaptive layout and shared-element durations for future commits.
    pub fn set_adaptive_duration(&self, spec: Option<nativeview_motion::AdaptiveDurationSpec>) {
        self.projection.set_adaptive_duration(spec);
    }

    /// Surface ID and named-scroll plan-build count (for browser count-guard tests).
    #[cfg(target_arch = "wasm32")] #[doc(hidden)]
    pub fn named_scroll_surface_id(&self) -> u64 { self.projection.id() }
    #[cfg(target_arch = "wasm32")] #[doc(hidden)]
    pub fn named_scroll_plan_builds(surface: u64) -> u64 { named_scroll::dom::plan_builds(surface) }

    /// Scrubs or releases a shared-element flight between commits: the running projection
    /// animations are replaced from the engine's state (read back through `currentTime`).
    /// Returns `false` when the element has no flight yet; the next commit (within
    /// [`projection::PENDING_COMMAND_TTL_MS`]) applies the command to the flight it starts, so
    /// a scrub sent with the event that navigates is not lost.
    pub fn apply_projection_command(&self, cmd: nativeview_motion::projection::ProjectionCommand) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            projection::relaunch(&self.projection, cmd)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.projection.advance_and_apply(0.0, None, cmd)
        }
    }
}

impl WebTableSystem for MotionWebSystem {
    fn slot(&self) -> TableSlot {
        Motion::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::STYLE
            .union(WebTableCaps::STYLE_BY_ROW)
            .union(WebTableCaps::STYLESHEET_COMPOSITOR)
            .union(WebTableCaps::PATCH_CSS)
            .union(WebTableCaps::REMOVE_NODE)
            .union(WebTableCaps::FRAME_HOOKS)
    }

    fn uses_stylesheet_compositor(&self, store: &NodeStore, node: NodeId) -> bool {
        store.try_row::<Motion>(node).is_some_and(|row| !row.scroll_animations().is_none())
    }

    fn write_patch_css(
        &self,
        store: &NodeStore,
        node: Option<NodeId>,
        naming: CssClassNaming,
        patch: RowPatchView<'_>,
        out: &mut String,
    ) {
        if let Some(rid) = patch.get_res_id(Motion::TRANSITIONS) {
            if rid.is_none() {
                out.push_str("transition:none;");
            } else if let Some(specs) = store.resource::<Transitions>(rid)
                && let Some((decls, _)) = compile_transition_decls(specs.iter())
            {
                out.push_str(&decls);
            }
        }
        if let Some(rid) = patch.get_res_id(Motion::ANIMATIONS) {
            let anims = store.resource::<Animations>(rid);
            let scroll = self.compile_cached_scroll(store, node, naming, anims.map_or(0, |a| a.len()));
            let instant = scroll.as_ref().map_or(&[][..], |r| r.instant.as_slice());
            if let Some(anims) = anims
                && let Some(rule) = self.compile_cached_animations(store, node, naming, anims, instant)
            {
                out.push_str(&rule.decls);
            } else {
                out.push_str("animation:none;");
                if !instant.is_empty() {
                    write_scroll_names(out, instant, false);
                    out.push_str(";animation-duration:var(--nv-scroll-duration,0ms);animation-fill-mode:both;animation-timing-function:linear;");
                }
            }
            if let Some(scroll) = scroll {
                // The state shorthand resets timeline and range, and its number of
                // timed slots may differ from the base rule.
                out.push_str(&scroll.timelines);
            }
        }
    }

    fn write_patch_reduced_anim_css(
        &self,
        store: &NodeStore,
        node: Option<NodeId>,
        naming: CssClassNaming,
        patch: RowPatchView<'_>,
        out: &mut String,
    ) {
        if let Some(rid) = patch.get_res_id(Motion::TRANSITIONS)
            && !rid.is_none()
            && let Some(specs) = store.resource::<Transitions>(rid)
            && let Some((_, Some(rm_decls))) = compile_transition_decls(specs.iter())
        {
            out.push_str(&rm_decls);
        }
        if let Some(rid) = patch.get_res_id(Motion::ANIMATIONS) {
            if rid.is_none() {
                if let Some(scroll) = self.compile_cached_scroll(store, node, naming, 0) {
                    write_scroll_names(out, &scroll.instant, true);
                    out.push_str("!important;");
                }
            } else if let Some(anims) = store.resource::<Animations>(rid)
                && let Some(rule) = self.patch_animations(store, node, naming, anims)
                && let Some(ref rm) = rule.reduced_motion_rule
            {
                out.push_str(&rm.decls);
            }
        }
    }

    fn resolve_patch_resources(
        &self,
        store: &NodeStore,
        node: NodeId,
        patch: RowPatchView<'_>,
        out: &mut ResolvedNodeStyle,
    ) {
        if let Some(rid) = patch.get_res_id(Motion::ANIMATIONS)
            && !rid.is_none()
            && let Some(anims) = store.resource::<Animations>(rid)
            && let Some(rule) = self.patch_animations(store, Some(node), out.class_naming(), anims)
        {
            for (name, body) in &rule.keyframes {
                out.push_keyframes(name.clone(), body.clone());
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn before_live_commit(
        &self,
        store: &NodeStore,
        changes: &nativeview_store::ChangeSet,
        live: &HashMap<NodeId, web_sys::Element>,
    ) {
        self.presence.before_live_commit(store, changes, live);
        projection::before_live_commit(&self.projection, store, changes, live);
        named_scroll::dom::commit(self.projection.id(), changes);
    }

    #[cfg(target_arch = "wasm32")]
    fn after_live_commit(&self, store: &NodeStore, live: &HashMap<NodeId, web_sys::Element>) {
        self.presence.after_live_commit(store, live);
        waapi_value::sync_authored(self.projection.id(), store, live);
        let inst = self.projection.id();
        backdrop::dom::sync_declarative(inst, store, live, |node| {
            self.presence.is_controlling_opacity(node, live) || waapi_value::is_controlling_opacity(inst, node)
        });
        projection::after_live_commit(&self.projection, store, live);
        named_scroll::dom::after_live_commit(inst, store, live);
    }

    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _dirty_words: u32) {
        #[cfg(target_arch = "wasm32")]
        named_scroll::dom::commit_node(self.projection.id(), store, node);
        self.presence.commit_node(ctx, store, node);
    }

    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.presence.remove_node(
            node,
            #[cfg(target_arch = "wasm32")]
            ctx.live_element,
        );
        #[cfg(target_arch = "wasm32")]
        {
            backdrop::dom::remove_node(self.projection.id(), node);
            waapi_value::remove_node(self.projection.id(), node, ctx.live_element);
            named_scroll::dom::remove_node(self.projection.id(), node);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = ctx;
    }

    fn reset(&self) {
        self.presence.reset();
        #[cfg(target_arch = "wasm32")]
        {
            backdrop::dom::reset(self.projection.id());
            waapi_value::reset_surface(self.projection.id());
            named_scroll::dom::reset(self.projection.id());
        }
        self.projection.reset();
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, _store: &NodeStore, node: NodeId, _tag: &str, _el: &web_sys::Element) {
        named_scroll::dom::retagged(self.projection.id(), node);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        self.presence.sync_connected(node, el, |name| {
            let Some(specs) = store.try_row::<Motion>(node).and_then(|row| store.resource::<Animations>(row.animations()))
            else { return false };
            [CssClassNaming::Readable, CssClassNaming::Compact].into_iter().any(|naming| {
                self.compile_cached_animations(store, Some(node), naming, specs, &[])
                    .is_some_and(|rule| rule.keyframes.iter().any(|(key, _)| key == name))
            })
        });
    }

    fn resolve_style(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
        let Some(row) = store.try_row::<Motion>(node) else {
            return;
        };
        let naming = out.class_naming();
        if let Some(specs) = store.resource::<Transitions>(row.transitions()) {
            let rule = {
                let mut cache = self.compiled.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(hit) = cache.get(specs.words()) {
                    hit.as_ref().map(|c| c.to_rule(naming))
                } else {
                    if cache.len() >= MAX_CACHED_RULES {
                        cache.clear();
                    }
                    let cached = compile_transition_decls(specs.iter())
                        .map(|(d, rm)| CachedTransition::from_decls(d, rm));
                    let rule = cached.as_ref().map(|c| c.to_rule(naming));
                    cache.insert(specs.words().into(), cached);
                    rule
                }
            };
            if let Some(rule) = rule {
                out.push_class_rule(rule.class_name, rule.decls);
                if let Some(rm) = rule.reduced_motion_rule {
                    out.push_media_rule(rm);
                }
                // Adjacent in-tree anchored nodes emit `position-area` by default, which CSS cannot
                // interpolate via `transition: inset`. When an `Inset`/`All` transition is active on a
                // non-`Overlay` anchored node, override `position-area` with explicit `anchor()` inset
                // coordinates so native CSS Anchor Positioning glides adjacent placements smoothly too.
                if !store.has::<Overlay>(node)
                    && resolve_transition_for(specs.iter(), TransitionProperty::Inset).is_some()
                    && let Some(resp) = store.try_row::<Responsive>(node)
                    && resp.has_anchor_target()
                    && let Some(ov_pl) = resp.anchor_placement().adjacent()
                {
                    let mut decls = String::with_capacity(80);
                    write_adjacent_anchor_inset_css(ov_pl, &mut decls);
                    let cls = format_plugin_class(naming, "nv-ai-", &[decls.as_bytes()]);
                    out.push_class_rule(cls, decls);
                }
            }
        }
        let animations = store.resource::<Animations>(row.animations());
        let scroll = self.compile_cached_scroll(store, Some(node), naming, animations.map_or(0, |a| a.len()));
        if let Some(rule) = &scroll {
            rule.emit(out);
        }
        if let Some(specs) = store.resource::<ScrollAnimations>(row.scroll_animations()) {
            let authored = authored_transform(store, node).unwrap_or(Transform2D::IDENTITY);
            named_scroll::resolve_at_rest(specs, authored, naming, out);
        }
        let instant = scroll.as_ref().map_or(&[][..], |r| r.instant.as_slice());
        if let Some(anims) = animations
            && let Some(rule) = self.compile_cached_animations(store, Some(node), naming, anims, instant)
        {
            for (name, body) in &rule.keyframes {
                out.push_keyframes(name.clone(), body.clone());
            }
            out.push_class_rule(rule.class_name.clone(), rule.decls.clone());
            if let Some(ref rm) = rule.reduced_motion_rule {
                out.push_media_rule(rm.clone());
            }
        }
        // A presence `enter` spec plays the entry as a WAAPI animation instead.
        if let Some(pose) = store.resource::<StartingPose>(row.starting_pose())
            && read_presence_motion(store, node).is_none_or(|p| p.enter.is_none())
            && let Some((class, decls)) = compile_starting_style(&pose.pose(), naming)
        {
            out.push_starting_style_class_rule(class, decls);
        }
    }
}
