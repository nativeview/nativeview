//! `wasm32` merged compositor transform group playback and backdrop-safe opacity routing for
//! [`super::dom::Driver`].

use nativeview_abi::NodeId;
use nativeview_motion::value::{MotionChannel, MotionValueArena, MotionValueId};
use nativeview_tables::transform::Transform2D;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use crate::waapi_dom::{element_animate, element_hold, set};

use super::Driver;
use super::super::follower::compile_waapi_value;
use super::super::merge::{
    merge_transform_group, ChannelInput, MergeOutcome, MergedTrack, TransformGroupKind,
};
use super::super::{
    transform_group, ValueChain, WaapiDirection, WaapiFill, WaapiValue, TRANSFORM_STYLE,
};

/// Group key for unified authored `Transform2D` + bound transform channels (`transform`).
pub(super) const GROUP_AUTHORED: u8 = TRANSFORM_STYLE.len() as u8;

/// Active merged compositor animations for one `(NodeId, group_key)` pair.
pub(in crate::waapi_value) struct RunningGroup {
    /// `(root, base_elapsed_ms)` for every channel participating in this group, used by
    /// `presentation_elapsed_s` to report exact elapsed time on interruption.
    pub(super) roots: Vec<(MotionValueId, f64)>,
    /// The finite root whose completion is driven by `tracks.last()`'s `finish` event (shorter
    /// concurrent finite roots use `unbound_timers` instead).
    pub(super) finish_root: Option<MotionValueId>,
    /// Merged native-property WAAPI tracks (`translate`, `scale`, `rotate`, `transform`, `perspective`).
    pub(super) tracks: Vec<Animation>,
    /// Persisted zero-duration hold of the resting native CSS property value.
    hold: Option<Animation>,
    /// `finish` listener attached to `tracks.last()`.
    on_finish: Option<Closure<dyn FnMut()>>,
}

impl RunningGroup {
    pub(super) fn cancel(self) {
        drop(self);
    }
}

impl Drop for RunningGroup {
    fn drop(&mut self) {
        if self.on_finish.is_some()
            && let Some(last) = self.tracks.last()
        {
            last.set_onfinish(None);
        }
        for anim in self.tracks.drain(..).chain(self.hold.take()) {
            anim.cancel();
        }
    }
}

impl Driver {
    /// Group key for `channel` on `node` (`GROUP_AUTHORED` when `node` carries authored
    /// `Transform2D` ops, else `transform_group(channel)`).
    pub(super) fn group_key_for(&self, node: NodeId, channel: MotionChannel) -> Option<u8> {
        if !channel.is_transform() {
            return None;
        }
        if self.authored.get(&node).is_some_and(|(tf, _)| tf.has_transform_ops()) {
            Some(GROUP_AUTHORED)
        } else {
            transform_group(channel).map(|g| g as u8)
        }
    }

    /// Resolves `TransformGroupKind` for `(node, group_key)`.
    fn group_kind(&self, node: NodeId, group_key: u8) -> Option<TransformGroupKind> {
        if group_key == GROUP_AUTHORED {
            let (tf, _) = self.authored.get(&node)?;
            tf.has_transform_ops().then_some(TransformGroupKind::Authored(*tf))
        } else {
            TransformGroupKind::from_index(usize::from(group_key))
        }
    }

    /// Whether `channel` belongs to `group_key`.
    fn channel_in_group(&self, group_key: u8, channel: MotionChannel) -> bool {
        if !channel.is_transform() {
            return false;
        }
        if group_key == GROUP_AUTHORED {
            true
        } else {
            transform_group(channel).is_some_and(|g| g as u8 == group_key)
        }
    }

    /// Presentation elapsed time (seconds) for `id` across all active merged transform groups.
    pub(super) fn group_presentation_elapsed_s(&self, id: MotionValueId) -> Option<f32> {
        for rg in self.running_groups.values() {
            if let Some(&(_, base_ms)) = rg.roots.iter().find(|&&(r, _)| r == id)
                && let Some(t_ms) = rg.tracks.last().and_then(Animation::current_time)
            {
                return Some(((base_ms + t_ms) / 1000.0) as f32);
            }
        }
        None
    }

    /// Cancels any fallback custom-property channel animations and composer hold for `(node, group_key)`,
    /// returning every cancelled channel's root `MotionValueId` so callers can re-arm unbound timers.
    fn cancel_fallback_group(&mut self, node: NodeId, group_key: u8) -> Vec<MotionValueId> {
        let mut stale = Vec::new();
        for &(n, ch) in self.running.keys() {
            if n == node && self.channel_in_group(group_key, ch) {
                stale.push((n, ch));
            }
        }
        let mut roots = Vec::with_capacity(stale.len());
        for key in stale {
            if let Some(r) = self.running.remove(&key) {
                if !roots.contains(&r.root) {
                    roots.push(r.root);
                }
                r.cancel();
            }
        }
        if let Some(composer) = self.composers.remove(&(node, usize::from(group_key))) {
            composer.cancel();
        }
        roots
    }

    fn sync_roots_with_dropped(
        &mut self,
        arena: &MotionValueArena,
        active_roots: &[MotionValueId],
        prev_group: Option<RunningGroup>,
        fallback_roots: Vec<MotionValueId>,
    ) {
        let mut to_sync: Vec<MotionValueId> = active_roots.to_vec();
        if let Some(old) = prev_group {
            for &(r, _) in &old.roots {
                if !to_sync.contains(&r) {
                    to_sync.push(r);
                }
            }
            old.cancel();
        }
        for r in fallback_roots {
            if !to_sync.contains(&r) {
                to_sync.push(r);
            }
        }
        for r in to_sync {
            self.sync_unbound(arena, r);
        }
    }

    /// Re-merges and launches all bound transform channels in `(node, group_key)` onto native
    /// compositor properties (`translate`/`scale`/`rotate`/`transform`/`perspective`), falling
    /// back to `--nv-mv-*` custom properties only for incompatible dual-infinite loops.
    pub(super) fn apply_transform_group(
        &mut self,
        arena: &MotionValueArena,
        node: NodeId,
        group_key: u8,
    ) {
        let Some(kind) = self.group_kind(node, group_key) else {
            let prev = self.running_groups.remove(&(node, group_key));
            let fb = self.cancel_fallback_group(node, group_key);
            self.sync_roots_with_dropped(arena, &[], prev, fb);
            return;
        };
        let mut inputs: Vec<ChannelInput> = Vec::new();
        let mut all_roots: Vec<MotionValueId> = Vec::new();
        let mut group_mask = 0u16;
        for b in arena.bindings_of(node) {
            if !self.channel_in_group(group_key, b.channel) {
                continue;
            }
            group_mask |= b.channel.bit();
            let Some((root, chain)) = ValueChain::resolve(arena, MotionValueId(b.value)) else {
                continue;
            };
            let current = match chain.eval(arena.value(root), arena.velocity(root)) {
                WaapiValue::Scalar(v) => v,
                WaapiValue::Color(_) => 0.0,
            };
            let active = compile_waapi_value(arena, root, &chain);
            if !all_roots.contains(&root) {
                all_roots.push(root);
            }
            inputs.push(ChannelInput { channel: b.channel, root, current, active });
        }
        if group_key == GROUP_AUTHORED
            && let Some((_, mask)) = self.authored.get_mut(&node)
        {
            *mask = group_mask;
        }

        if inputs.is_empty() {
            let prev = self.running_groups.remove(&(node, group_key));
            let fb = self.cancel_fallback_group(node, group_key);
            self.sync_roots_with_dropped(arena, &[], prev, fb);
            return;
        }

        let Some(el) = self.element(node) else {
            let prev = self.running_groups.remove(&(node, group_key));
            let fb = self.cancel_fallback_group(node, group_key);
            for inp in &inputs {
                self.defer(node, inp.channel);
            }
            self.sync_roots_with_dropped(arena, &all_roots, prev, fb);
            return;
        };
        for inp in &inputs {
            self.pending.retain(|&p| p != (node, inp.channel));
        }

        match merge_transform_group(kind, &inputs) {
            MergeOutcome::FallbackCustomProps => {
                // Incompatible dual-infinite periods: launch `--nv-mv-*` fallback BEFORE
                // cancelling any prior merged group so no frame paints unstyled.
                let prev_group = self.running_groups.remove(&(node, group_key));
                match kind {
                    TransformGroupKind::Authored(tf) => {
                        self.compose_authored_fallback(arena, node, &el, tf);
                    }
                    _ => {
                        self.compose(node, usize::from(group_key), &el);
                    }
                }
                for inp in &inputs {
                    self.apply_single(arena, node, inp.channel);
                }
                self.sync_roots_with_dropped(arena, &all_roots, prev_group, Vec::new());
            }
            MergeOutcome::StaticHold { property, value } => {
                let frame = js_sys::Object::new();
                set(&frame, property, &JsValue::from_str(&value));
                let hold = element_hold(&el, &frame);
                let prev_group = self.running_groups.remove(&(node, group_key));
                let fb = self.cancel_fallback_group(node, group_key);
                let roots = inputs.iter().map(|i| (i.root, 0.0)).collect();
                self.running_groups.insert(
                    (node, group_key),
                    RunningGroup { roots, finish_root: None, tracks: Vec::new(), hold, on_finish: None },
                );
                self.sync_roots_with_dropped(arena, &all_roots, prev_group, fb);
            }
            MergeOutcome::Composited { property, tracks, hold_value, total_ms, seek_ms } => {
                let frame = js_sys::Object::new();
                set(&frame, property, &JsValue::from_str(&hold_value));
                let hold = element_hold(&el, &frame);

                // Determine `base_elapsed_ms` for interruption readback and the longest finite
                // root whose completion rides `tracks.last().onfinish`.
                let mut root_bases: Vec<(MotionValueId, f64)> = Vec::with_capacity(inputs.len());
                let mut finish_root: Option<(MotionValueId, f64)> = None;
                let passthrough = seek_ms > 0.0;
                for inp in &inputs {
                    let base = match &inp.active {
                        Some((_, elapsed_ms)) if !passthrough => *elapsed_ms,
                        _ => 0.0,
                    };
                    if !root_bases.iter().any(|&(r, _)| r == inp.root) {
                        root_bases.push((inp.root, base));
                    }
                    if total_ms.is_finite()
                        && let Some((plan, elapsed_ms)) = &inp.active
                        && plan.total_ms.is_finite()
                    {
                        let rem = (plan.total_ms - *elapsed_ms).max(0.0);
                        if finish_root.is_none_or(|(_, best)| rem > best) {
                            finish_root = Some((inp.root, rem));
                        }
                    }
                }
                let finish_root_id = finish_root
                    .filter(|&(_, rem)| (rem - total_ms).abs() <= 2.0 || passthrough)
                    .map(|(r, _)| r);

                let time_scale = arena.time_scale();
                let mut launched = Vec::with_capacity(tracks.len());
                for tr in &tracks {
                    if let Some(anim) = launch_merged_track(&el, property, tr) {
                        if (time_scale - 1.0).abs() > 1e-6 {
                            set(anim.unchecked_ref(), "playbackRate", &JsValue::from_f64(f64::from(time_scale)));
                        }
                        if seek_ms > 0.0 {
                            anim.set_current_time(Some(seek_ms));
                        }
                        launched.push(anim);
                    }
                }
                let mut on_finish = None;
                if let Some(froot) = finish_root_id
                    && let Some(last) = launched.last()
                {
                    let (values, serial) = (self.values, arena.animation_serial(froot));
                    let cb: Closure<dyn FnMut()> =
                        Closure::new(move || values.with_arena(|a| a.finish_presented(froot, serial)));
                    last.set_onfinish(Some(cb.as_ref().unchecked_ref()));
                    on_finish = Some(cb);
                }

                // Cancel previous group & fallback tracks AFTER new tracks are live, then
                // re-arm unbound timers for any dropped roots whose channel was unbound.
                let prev_group = self.running_groups.remove(&(node, group_key));
                let fb = self.cancel_fallback_group(node, group_key);
                self.running_groups.insert(
                    (node, group_key),
                    RunningGroup {
                        roots: root_bases,
                        finish_root: finish_root_id,
                        tracks: launched,
                        hold,
                        on_finish,
                    },
                );
                self.sync_roots_with_dropped(arena, &all_roots, prev_group, fb);
            }
        }
    }

    /// Re-evaluates all transform groups on `node` when its authored `Transform2D` changes.
    pub(in super::super) fn refresh_node_transforms(
        &mut self,
        arena: &MotionValueArena,
        node: NodeId,
        next_tf: Option<Transform2D>,
    ) {
        let prev_had = self.authored.get(&node).is_some_and(|(tf, _)| tf.has_transform_ops());
        let next_has = next_tf.is_some_and(|tf| tf.has_transform_ops());
        if let Some(tf) = next_tf.filter(|t| t.has_transform_ops()) {
            let mask = arena.bindings_of(node).iter().fold(0, |m, b| m | b.channel.bit())
                & nativeview_motion::TRANSFORM_CHANNEL_BITS;
            if self.authored.get(&node).is_some_and(|(prev, bound)| {
                *bound == mask && crate::transform_key(prev) == crate::transform_key(&tf)
            }) {
                return;
            }
            // Cancel individual non-authored groups before switching to unified `GROUP_AUTHORED`.
            let mut dropped = Vec::new();
            if !prev_had {
                for g in 0..GROUP_AUTHORED {
                    if let Some(old) = self.running_groups.remove(&(node, g)) {
                        for &(r, _) in &old.roots {
                            if !dropped.contains(&r) {
                                dropped.push(r);
                            }
                        }
                        old.cancel();
                    }
                    for r in self.cancel_fallback_group(node, g) {
                        if !dropped.contains(&r) {
                            dropped.push(r);
                        }
                    }
                }
            }
            self.authored.insert(node, (tf, mask));
            if mask != 0 {
                self.apply_transform_group(arena, node, GROUP_AUTHORED);
            }
            for r in dropped {
                self.sync_unbound(arena, r);
            }
        } else if prev_had || next_has {
            self.authored.remove(&node);
            let old = self.running_groups.remove(&(node, GROUP_AUTHORED));
            let fb = self.cancel_fallback_group(node, GROUP_AUTHORED);
            let mut groups = Vec::new();
            for b in arena.bindings_of(node) {
                if let Some(g) = transform_group(b.channel).map(|g| g as u8)
                    && !groups.contains(&g)
                {
                    groups.push(g);
                }
            }
            for g in groups {
                self.apply_transform_group(arena, node, g);
            }
            self.sync_roots_with_dropped(arena, &[], old, fb);
        }
    }
}

fn launch_merged_track(el: &Element, property: &str, track: &MergedTrack) -> Option<Animation> {
    let frames = js_sys::Array::new_with_length(track.keyframes.len() as u32);
    for (i, (offset, val)) in track.keyframes.iter().enumerate() {
        let obj = js_sys::Object::new();
        set(&obj, "offset", &JsValue::from_f64(*offset));
        set(&obj, property, &JsValue::from_str(val));
        frames.set(i as u32, obj.into());
    }
    let options = track_options(track.delay_ms, track.duration_ms, track.iterations, track.direction, track.fill);
    element_animate(el, &frames, &options)
}

pub(super) fn track_options(
    delay_ms: f64,
    duration_ms: f64,
    iterations: f64,
    direction: WaapiDirection,
    fill: WaapiFill,
) -> js_sys::Object {
    let options = js_sys::Object::new();
    set(&options, "duration", &JsValue::from_f64(duration_ms));
    set(&options, "delay", &JsValue::from_f64(delay_ms));
    set(&options, "iterations", &JsValue::from_f64(iterations));
    set(&options, "easing", &JsValue::from_str("linear"));
    let dir = match direction {
        WaapiDirection::Normal => "normal",
        WaapiDirection::Alternate => "alternate",
    };
    set(&options, "direction", &JsValue::from_str(dir));
    let fill_str = match fill {
        WaapiFill::None => "none",
        WaapiFill::Forwards => "forwards",
    };
    set(&options, "fill", &JsValue::from_str(fill_str));
    options
}
