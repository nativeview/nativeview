//! Web DOM & SSR adapter for `nativeview-motion` ([`MotionWebSystem`]): zero-JS native CSS
//! `transition` compilation with springs expressed as CSS `linear()` easings, `@keyframes`
//! animations, `@starting-style` mount entry poses, scroll-driven animations, and automatic
//! `@media (prefers-reduced-motion:reduce)` handling. [`waapi_value`] plays
//! `nativeview_motion::value` motion values with compiled Web Animations. No script runs per
//! frame.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_abi::num::{write_f32, write_u64};
use nativeview_backend_web::css::{format_plugin_class, CssClassNaming};
use nativeview_backend_web::media_css::{CompiledConditionalRule, ConditionalTier};
use nativeview_backend_web::overlay_anchor::write_adjacent_anchor_inset_css;
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_motion::{
    read_presence_motion, resolve_transition_for, Animations, EasingCurve, KeyframeChannel, Motion, ScrollAnimations,
    SpringSpec, StartingPose, StepPosition, TransitionProperty, TransitionSpec, Transitions,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{Overlay, Responsive, Transform};
use nativeview_tables::transform::Transform2D;

mod keyframes;
pub mod presence;
pub mod projection;
mod scroll_anim;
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

/// `linear()` segments per damped spring oscillation (keeps the painted curve within ~1-2 % of
/// the native one, measured in `spring_linear_easing_tracks_the_native_curve_*`).
const SEGMENTS_PER_OSCILLATION: f32 = 20.0;
/// Segment bounds of a spring `linear()` easing (≤ 129 stops at 3 decimals, ~800 bytes).
const MIN_SPRING_SEGMENTS: u16 = 24;
const MAX_SPRING_SEGMENTS: u16 = 128;
/// `cubic-bezier` stand-ins for engines without CSS `linear()` (Safari < 17.2): a back-out
/// curve for springs that overshoot, a quint ease-out otherwise.
const OVERSHOOT_FALLBACK: EasingCurve = EasingCurve::CubicBezier(0.34, 1.56, 0.64, 1.0);
const SETTLE_FALLBACK: EasingCurve = EasingCurve::CubicBezier(0.22, 1.0, 0.36, 1.0);
/// Memoized rule count before the content-keyed cache is reset.
const MAX_CACHED_RULES: usize = 512;
pub(crate) const REDUCED_MOTION_COND: &str = "(prefers-reduced-motion:reduce)";
const REDUCED_MOTION_ALL_INSTANT_DECLS: &str =
    "transition-duration:0ms!important;transition-delay:0ms!important;";

/// Canonical CSS property identifier of `prop` (the first of [`properties_css`]).
pub const fn property_css(prop: TransitionProperty) -> &'static str {
    properties_css(prop)[0]
}

/// Writes the CSS timing function of `curve`: keywords, `cubic-bezier(...)`, or for springs a
/// `linear(...)` easing sampled from the same closed-form response native backends evaluate.
pub fn write_easing_css(curve: EasingCurve, out: &mut String) {
    match curve.sanitized() {
        EasingCurve::Linear => out.push_str("linear"),
        EasingCurve::Ease => out.push_str("ease"),
        EasingCurve::EaseIn => out.push_str("ease-in"),
        EasingCurve::EaseOut => out.push_str("ease-out"),
        EasingCurve::EaseInOut => out.push_str("ease-in-out"),
        EasingCurve::CubicBezier(x1, y1, x2, y2) => {
            out.push_str("cubic-bezier(");
            for (i, v) in [x1, y1, x2, y2].into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_f32(out, v);
            }
            out.push(')');
        }
        EasingCurve::Step { count, position } => {
            out.push_str("steps(");
            write_u64(out, u64::from(count));
            out.push(',');
            out.push_str(match position {
                StepPosition::JumpStart => "jump-start",
                StepPosition::JumpEnd => "jump-end",
                StepPosition::JumpNone => "jump-none",
                StepPosition::JumpBoth => "jump-both",
            });
            out.push(')');
        }
        spring @ EasingCurve::Spring(spec) => {
            let segments = spring_segments(&spec);
            out.push_str("linear(");
            for i in 0..=segments {
                if i > 0 {
                    out.push(',');
                }
                write_f32(out, spring.sample(f32::from(i) / f32::from(segments)));
            }
            out.push(')');
        }
    }
}

/// `linear()` segments for `spec`: [`SEGMENTS_PER_OSCILLATION`] per damped oscillation over the
/// settle duration, clamped to `[MIN_SPRING_SEGMENTS, MAX_SPRING_SEGMENTS]`.
fn spring_segments(spec: &SpringSpec) -> u16 {
    let zeta = spec.damping_ratio();
    let damped = spec.angular_frequency() * (1.0 - zeta * zeta).max(0.0).sqrt();
    let oscillations = damped * spec.settle_duration_s() / std::f32::consts::TAU;
    let segments = (oscillations * SEGMENTS_PER_OSCILLATION).ceil();
    segments.clamp(f32::from(MIN_SPRING_SEGMENTS), f32::from(MAX_SPRING_SEGMENTS)) as u16
}

/// `cubic-bezier` stand-in for `curve` where CSS `linear()` is unsupported (`None` for
/// non-spring curves, which need no fallback).
pub(crate) fn legacy_fallback(curve: EasingCurve) -> Option<EasingCurve> {
    let EasingCurve::Spring(spec) = curve else {
        return None;
    };
    Some(if spec.damping_ratio() < 1.0 { OVERSHOOT_FALLBACK } else { SETTLE_FALLBACK })
}

/// Every CSS property `prop` transitions: [`property_css`], plus `clip-path` for
/// [`TransitionProperty::CornerShape`], whose `shape()` clip stands in for `corner-shape` in
/// browsers without it (the clip of every rect has the same command structure, so it
/// interpolates).
pub const fn properties_css(prop: TransitionProperty) -> &'static [&'static str] {
    match prop {
        TransitionProperty::CornerShape => &["corner-shape", "clip-path"],
        TransitionProperty::All => &["all"],
        TransitionProperty::BackgroundColor => &["background-color"],
        TransitionProperty::Color => &["color"],
        TransitionProperty::BorderColor => &["border-color"],
        TransitionProperty::Opacity => &["opacity"],
        TransitionProperty::BorderRadius => &["border-radius"],
        TransitionProperty::Transform => &["transform"],
        TransitionProperty::Width => &["width"],
        TransitionProperty::Height => &["height"],
        TransitionProperty::Padding => &["padding"],
        TransitionProperty::Gap => &["gap"],
        TransitionProperty::Inset => &["inset"],
        TransitionProperty::Filter => &["filter"],
        TransitionProperty::BackdropFilter => &["backdrop-filter", "-webkit-backdrop-filter"],
    }
}

/// Writes the `transition` list items of `spec`, one per [`properties_css`] entry (e.g.
/// `background-color 150ms ease-out 25ms`).
pub fn write_transition_entry(spec: &TransitionSpec, out: &mut String) {
    for (idx, property) in properties_css(spec.property).iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(property);
        out.push(' ');
        write_u64(out, u64::from(spec.duration_ms.0));
        out.push_str("ms ");
        write_easing_css(spec.easing, out);
        if spec.delay_ms.0 > 0 {
            out.push(' ');
            write_u64(out, u64::from(spec.delay_ms.0));
            out.push_str("ms");
        }
    }
}

/// Writes a `transition:<list>;` declaration; with `legacy`, springs use their `cubic-bezier`
/// stand-in.
fn write_transition_list(specs: impl Iterator<Item = TransitionSpec>, legacy: bool, out: &mut String) {
    out.push_str("transition:");
    for (idx, mut spec) in specs.enumerate() {
        if idx > 0 {
            out.push(',');
        }
        if legacy {
            spec.easing = legacy_fallback(spec.easing).unwrap_or(spec.easing);
        }
        write_transition_entry(&spec, out);
    }
    out.push(';');
}

/// Content-addressed `transition` rule (`nv-t-<8hex>`) plus the optional shared
/// `@media (prefers-reduced-motion:reduce)` override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledTransitionRule {
    pub class_name: String,
    pub decls: String,
    pub reduced_motion_rule: Option<CompiledConditionalRule>,
}

/// Writes `name:<v0>ms,<v1>ms...!important;` with `ms_of` per spec.
fn write_ms_list(
    specs: impl Iterator<Item = TransitionSpec>,
    name: &str,
    ms_of: impl Fn(&TransitionSpec) -> u32,
    out: &mut String,
) {
    out.push_str(name);
    out.push(':');
    // One value per transitioned CSS property, aligned with `write_transition_entry`.
    for (idx, spec) in specs.flat_map(|s| properties_css(s.property).iter().map(move |_| s)).enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_u64(out, u64::from(ms_of(&spec)));
        out.push_str("ms");
    }
    out.push_str("!important;");
}

fn compile_transition_decls<I>(specs: I) -> Option<(String, Option<String>)>
where
    I: Iterator<Item = TransitionSpec> + Clone,
{
    specs.clone().next()?;
    let mut decls = String::new();
    // Engines without `linear()` drop the second declaration and keep the `cubic-bezier`
    // stand-ins of the first.
    if specs.clone().any(|s| legacy_fallback(s.easing).is_some()) {
        write_transition_list(specs.clone(), true, &mut decls);
    }
    write_transition_list(specs.clone(), false, &mut decls);

    let rm_decls = specs.clone().any(|s| s.reduced_motion_instant).then(|| {
        if specs.clone().all(|s| s.reduced_motion_instant) {
            REDUCED_MOTION_ALL_INSTANT_DECLS.to_owned()
        } else {
            let snapped = |s: &TransitionSpec, ms: u32| if s.reduced_motion_instant { 0 } else { ms };
            let mut buf = String::new();
            write_ms_list(specs.clone(), "transition-duration", |s| snapped(s, s.duration_ms.0), &mut buf);
            write_ms_list(specs.clone(), "transition-delay", |s| snapped(s, s.delay_ms.0), &mut buf);
            buf
        }
    });
    Some((decls, rm_decls))
}

/// Compiles `specs` into a content-addressed `transition` rule under `naming` and, when any spec
/// snaps under reduced motion, a deduplicated `@media (prefers-reduced-motion:reduce)` override.
pub fn compile_transitions_with_naming<I>(
    specs: I,
    naming: CssClassNaming,
) -> Option<CompiledTransitionRule>
where
    I: Iterator<Item = TransitionSpec> + Clone,
{
    let (decls, rm_decls) = compile_transition_decls(specs)?;
    let reduced_motion_rule = rm_decls.map(|rm| {
        CompiledConditionalRule::new_with(
            naming,
            ConditionalTier::Media,
            REDUCED_MOTION_COND.to_owned(),
            rm,
        )
    });
    Some(CompiledTransitionRule {
        class_name: format_plugin_class(naming, "nv-t-", &[decls.as_bytes()]),
        decls,
        reduced_motion_rule,
    })
}

/// Compiles `specs` into a content-addressed `transition` rule using [`CssClassNaming::default`].
pub fn compile_transitions<I>(specs: I) -> Option<CompiledTransitionRule>
where
    I: Iterator<Item = TransitionSpec> + Clone,
{
    compile_transitions_with_naming(specs, CssClassNaming::default())
}

#[derive(Debug, Clone)]
struct CachedTransition {
    decls: String,
    classes: [String; 2],
    rm: Option<(String, [String; 2])>,
}

impl CachedTransition {
    fn from_decls(decls: String, rm_decls: Option<String>) -> Self {
        let classes = [
            format_plugin_class(CssClassNaming::Readable, "nv-t-", &[decls.as_bytes()]),
            format_plugin_class(CssClassNaming::Compact, "nv-t-", &[decls.as_bytes()]),
        ];
        let rm = rm_decls.map(|rm| {
            let r = CompiledConditionalRule::new_with(
                CssClassNaming::Readable,
                ConditionalTier::Media,
                REDUCED_MOTION_COND.to_owned(),
                rm.clone(),
            );
            let c = CompiledConditionalRule::new_with(
                CssClassNaming::Compact,
                ConditionalTier::Media,
                REDUCED_MOTION_COND.to_owned(),
                rm.clone(),
            );
            (rm, [r.class_name, c.class_name])
        });
        Self { decls, classes, rm }
    }

    fn to_rule(&self, naming: CssClassNaming) -> CompiledTransitionRule {
        let idx = match naming {
            CssClassNaming::Readable => 0,
            CssClassNaming::Compact => 1,
        };
        CompiledTransitionRule {
            class_name: self.classes[idx].clone(),
            decls: self.decls.clone(),
            reduced_motion_rule: self.rm.as_ref().map(|(rm_decls, names)| {
                CompiledConditionalRule::with_class_name(
                    ConditionalTier::Media,
                    names[idx].clone(),
                    REDUCED_MOTION_COND.to_owned(),
                    rm_decls.clone(),
                )
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ScrollAnimCacheKey {
    naming: u8,
    words: Box<[u32]>,
    authored_tf: Option<[u32; 5]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct AnimationCacheKey {
    naming: u8,
    words: Box<[u32]>,
    authored_tf: Option<[u32; 5]>,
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
    store.try_row::<Transform>(node).map(|t| Transform2D {
        translate_x: t.translate_x(),
        translate_y: t.translate_y(),
        scale_x: t.scale_x(),
        scale_y: t.scale_y(),
        rotate_deg: t.rotate_deg(),
        origin_x: t.origin_x(),
        origin_y: t.origin_y(),
    })
}

#[inline]
fn transform_key(tf: &Transform2D) -> [u32; 5] {
    [
        canonical_f32_bits(tf.translate_x),
        canonical_f32_bits(tf.translate_y),
        canonical_f32_bits(tf.scale_x),
        canonical_f32_bits(tf.scale_y),
        canonical_f32_bits(tf.rotate_deg),
    ]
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
#[derive(Debug, Default)]
pub struct MotionWebSystem {
    compiled: Mutex<HashMap<Box<[u32]>, Option<CachedTransition>>>,
    compiled_scroll: Mutex<HashMap<ScrollAnimCacheKey, Option<Arc<CompiledScrollAnimationRule>>>>,
    compiled_animations: Mutex<HashMap<AnimationCacheKey, Option<Arc<CompiledAnimationRule>>>>,
    presence: WebPresence,
    projection: projection::WebProjection,
}

impl MotionWebSystem {
    pub fn new() -> Self {
        nativeview_motion::register_motion_style_hook();
        Self::default()
    }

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
        WebTableCaps::STYLE.union(WebTableCaps::REMOVE_NODE).union(WebTableCaps::FRAME_HOOKS)
    }

    #[cfg(target_arch = "wasm32")]
    fn before_live_commit(
        &self,
        store: &NodeStore,
        changes: &nativeview_store::ChangeSet,
        live: &HashMap<NodeId, web_sys::Element>,
    ) {
        projection::before_live_commit(&self.projection, store, changes, live);
    }

    #[cfg(target_arch = "wasm32")]
    fn after_live_commit(&self, store: &NodeStore, live: &HashMap<NodeId, web_sys::Element>) {
        projection::after_live_commit(&self.projection, store, live);
    }

    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _dirty_words: u32) {
        self.presence.commit_node(ctx, store, node);
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.presence.remove_node(node);
    }

    fn reset(&self) {
        self.presence.reset();
        self.projection.reset();
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, _store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        self.presence.sync_connected(node, el);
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
        if let Some(scroll_specs) = store.resource::<ScrollAnimations>(row.scroll_animations()) {
            let authored_tf = if has_transform_track(scroll_specs) {
                authored_transform(store, node)
            } else {
                None
            };
            let key = ScrollAnimCacheKey {
                naming: naming_tag(naming),
                words: scroll_specs.words().into(),
                authored_tf: authored_tf.as_ref().map(transform_key),
            };
            let rule = memoized(&self.compiled_scroll, key, || {
                compile_scroll_animations_for_transform(scroll_specs, authored_tf, naming).map(Arc::new)
            });
            if let Some(rule) = rule {
                for &(prop_key, prop_css) in &rule.properties {
                    out.push_at_rule(prop_key, prop_css);
                }
                for (name, body) in &rule.keyframes {
                    out.push_keyframes(name.clone(), body.clone());
                }
                out.push_supports_class_rule(
                    rule.class_name.clone(),
                    rule.supports_condition,
                    rule.decls.clone(),
                );
                if let Some(ref rm) = rule.reduced_motion_rule {
                    out.push_media_rule(rm.clone());
                }
            }
        }
        if let Some(anims) = store.resource::<Animations>(row.animations()) {
            let uses_tf = anims.iter().any(|a| {
                KeyframeChannel::ALL
                    .into_iter()
                    .any(|ch| ch.is_transform() && a.channel_mask() & ch.bit() != 0)
            });
            let authored_tf = if uses_tf { authored_transform(store, node) } else { None }
                .unwrap_or(Transform2D::IDENTITY);
            let key = AnimationCacheKey {
                naming: naming_tag(naming),
                words: anims.words().into(),
                authored_tf: uses_tf.then(|| transform_key(&authored_tf)),
            };
            let rule = memoized(&self.compiled_animations, key, || {
                compile_animations(anims, authored_tf, naming).map(Arc::new)
            });
            if let Some(rule) = rule {
                for (name, body) in &rule.keyframes {
                    out.push_keyframes(name.clone(), body.clone());
                }
                out.push_class_rule(rule.class_name.clone(), rule.decls.clone());
                if let Some(ref rm) = rule.reduced_motion_rule {
                    out.push_media_rule(rm.clone());
                }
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
