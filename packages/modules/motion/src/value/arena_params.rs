//! Typed per-node parameter bindings ([`ParamBinding`]) driving generic [`NvParamOverride`]
//! records from [`MotionValue`] lanes with zero steady-state allocations.

use std::sync::Arc;

use nativeview_abi::{
    push_unique, ColorRgba, NodeId, NvParamOverride, NV_PARAM_OVERRIDE_COLOR_RGBA,
    NV_PARAM_OVERRIDE_F32, NV_PARAM_OVERRIDE_I32, NV_PARAM_OVERRIDE_KIND_MAX,
    NV_PARAM_OVERRIDE_VEC2, NV_PARAM_OVERRIDE_VEC3, NV_PARAM_OVERRIDE_VEC4,
};
use nativeview_engine::ScenePublishOverrides;

use super::arena::{MotionValueArena, MotionValueId, CHANGED_CHANNEL, CHANGED_PARAM};
use super::derived::ValueKind;
use super::{MotionValue, MotionValues};

/// Maximum upstream hops walked when checking whether a parameter lane is actively animating.
const MAX_ANIM_WALK_DEPTH: usize = 16;

/// One direct binding of 1..=4 motion value slots to a typed per-node parameter override
/// (`NV_PARAM_OVERRIDE_*`), sorted in [`MotionValueArena`] ascending by `(node.raw(), key)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamBinding {
    /// Driven node.
    pub node: NodeId,
    /// Parameter kind (`NV_PARAM_OVERRIDE_*`).
    pub kind: u32,
    /// Parameter key (`xxh64(name, 0)`).
    pub key: u64,
    /// Bound value slot ids (`MotionValueId.0`) for active lanes `0..lane_count_for_kind(kind)`.
    pub values: [u32; 4],
}

const _: () = {
    assert!(core::mem::size_of::<ParamBinding>() == 32);
};

/// Returns the number of active [`MotionValueId`] lanes required for `kind`
/// (`NV_PARAM_OVERRIDE_*`), or `0` for an unknown kind.
#[inline]
pub const fn lane_count_for_kind(kind: u32) -> usize {
    match kind {
        NV_PARAM_OVERRIDE_F32 | NV_PARAM_OVERRIDE_I32 | NV_PARAM_OVERRIDE_COLOR_RGBA => 1,
        NV_PARAM_OVERRIDE_VEC2 => 2,
        NV_PARAM_OVERRIDE_VEC3 => 3,
        NV_PARAM_OVERRIDE_VEC4 => 4,
        _ => 0,
    }
}

impl MotionValueArena {
    /// Binds `ids[..lane_count_for_kind(kind)]` to `(node, key)` with `kind`
    /// (`NV_PARAM_OVERRIDE_*`), replacing any existing parameter binding for `(node, key)`.
    ///
    /// Rejects (`false`) null nodes, invalid `kind > NV_PARAM_OVERRIDE_KIND_MAX`, dead lane ids,
    /// or value-kind mismatches (`NV_PARAM_OVERRIDE_COLOR_RGBA` requires a color slot; scalar and
    /// vector/integer kinds require scalar `f32` slots).
    pub fn bind_param(
        &mut self,
        node: NodeId,
        key: u64,
        kind: u32,
        ids: [MotionValueId; 4],
    ) -> bool {
        self.sync_clock();
        if node.is_null() || kind > NV_PARAM_OVERRIDE_KIND_MAX {
            return false;
        }
        let lanes = lane_count_for_kind(kind);
        if lanes == 0 {
            return false;
        }
        let want_color = kind == NV_PARAM_OVERRIDE_COLOR_RGBA;
        let mut values = [0u32; 4];
        for i in 0..lanes {
            let Some(vk) = self.kind(ids[i]) else {
                return false;
            };
            if vk.is_color() != want_color {
                return false;
            }
            values[i] = ids[i].0;
        }
        let binding = ParamBinding { node, kind, key, values };
        match self
            .param_bindings
            .binary_search_by_key(&(node.raw(), key), |b| (b.node.raw(), b.key))
        {
            Ok(i) => self.param_bindings[i] = binding,
            Err(i) => self.param_bindings.insert(i, binding),
        }
        self.released_params.retain(|&(n, k)| (n, k) != (node, key));
        for &id in &ids[..lanes] {
            self.slots[id.index()].changed_mask |= CHANGED_PARAM;
        }
        self.notify_param_binding(node, key, true);
        true
    }

    /// Removes `node`'s parameter binding for `key`; the next publish notifies hosts to restore
    /// authored values.
    pub fn unbind_param(&mut self, node: NodeId, key: u64) {
        if let Ok(i) = self
            .param_bindings
            .binary_search_by_key(&(node.raw(), key), |b| (b.node.raw(), b.key))
        {
            self.param_bindings.remove(i);
            self.release_param_binding(node, key);
        }
    }

    /// Removes `node`'s parameter binding for `key` only while its active lanes still match
    /// `expected_ids`, so a stale cleanup never clobbers a replacement binding on `(node, key)`.
    pub fn unbind_param_values(
        &mut self,
        node: NodeId,
        key: u64,
        expected_ids: [MotionValueId; 4],
    ) {
        if let Ok(i) = self
            .param_bindings
            .binary_search_by_key(&(node.raw(), key), |b| (b.node.raw(), b.key))
        {
            let b = self.param_bindings[i];
            let lanes = lane_count_for_kind(b.kind);
            if (0..lanes).all(|l| b.values[l] == expected_ids[l].0) {
                self.param_bindings.remove(i);
                self.release_param_binding(node, key);
            }
        }
    }

    /// Generation- and kind-checked variant of [`Self::unbind_param_values`] for view cleanups.
    #[cfg(feature = "view")]
    pub(super) fn unbind_param_checked(
        &mut self,
        node: NodeId,
        key: u64,
        kind: u32,
        expected: [(MotionValueId, u32); 4],
    ) {
        let lanes = lane_count_for_kind(kind);
        if lanes == 0 {
            return;
        }
        if !(0..lanes).all(|l| self.is_live(expected[l].0, expected[l].1)) {
            return;
        }
        if let Ok(i) = self
            .param_bindings
            .binary_search_by_key(&(node.raw(), key), |b| (b.node.raw(), b.key))
        {
            let b = self.param_bindings[i];
            if b.kind == kind && (0..lanes).all(|l| b.values[l] == expected[l].0.0) {
                self.param_bindings.remove(i);
                self.release_param_binding(node, key);
            }
        }
    }

    pub(super) fn retain_param_nodes(&mut self, mut live: impl FnMut(NodeId) -> bool) {
        let mut i = 0;
        while i < self.param_bindings.len() {
            let b = self.param_bindings[i];
            if live(b.node) {
                i += 1;
            } else {
                self.param_bindings.remove(i);
                self.release_param_binding(b.node, b.key);
            }
        }
    }

    pub(super) fn prune_param_bindings_for_value(&mut self, idx: u32) {
        let mut i = 0;
        while i < self.param_bindings.len() {
            let b = self.param_bindings[i];
            let lanes = lane_count_for_kind(b.kind);
            if b.values[..lanes].contains(&idx) {
                self.param_bindings.remove(i);
                self.release_param_binding(b.node, b.key);
            } else {
                i += 1;
            }
        }
    }

    pub(super) fn release_param_binding(&mut self, node: NodeId, key: u64) {
        if !self.released_params.contains(&(node, key)) {
            self.released_params.push((node, key));
        }
        self.notify_param_binding(node, key, false);
    }

    pub(super) fn notify_param_binding(&mut self, node: NodeId, key: u64, bound: bool) {
        self.publish_dirty = true;
        self.override_epoch = self.override_epoch.wrapping_add(1);
        if let Some(mut observer) = self.observer.take() {
            observer.param_binding_changed(self, node, key, bound);
            self.observer = Some(observer);
        }
    }

    /// All parameter bindings, sorted ascending by `(node.raw(), key)`.
    #[inline]
    pub fn param_bindings(&self) -> &[ParamBinding] {
        &self.param_bindings
    }

    /// Parameter bindings of `node` (a contiguous, key-sorted run).
    #[inline]
    pub fn param_bindings_of(&self, node: NodeId) -> &[ParamBinding] {
        let raw = node.raw();
        let start = self.param_bindings.partition_point(|b| b.node.raw() < raw);
        let end = start + self.param_bindings[start..].partition_point(|b| b.node.raw() == raw);
        &self.param_bindings[start..end]
    }

    #[inline]
    fn eval_param_binding(&self, b: &ParamBinding) -> NvParamOverride {
        let ov = match b.kind {
            NV_PARAM_OVERRIDE_F32 => {
                NvParamOverride::f32(b.node, b.key, self.slots[b.values[0] as usize].value)
            }
            NV_PARAM_OVERRIDE_VEC2 => NvParamOverride::vec2(
                b.node,
                b.key,
                [
                    self.slots[b.values[0] as usize].value,
                    self.slots[b.values[1] as usize].value,
                ],
            ),
            NV_PARAM_OVERRIDE_VEC3 => NvParamOverride::vec3(
                b.node,
                b.key,
                [
                    self.slots[b.values[0] as usize].value,
                    self.slots[b.values[1] as usize].value,
                    self.slots[b.values[2] as usize].value,
                ],
            ),
            NV_PARAM_OVERRIDE_VEC4 => NvParamOverride::vec4(
                b.node,
                b.key,
                [
                    self.slots[b.values[0] as usize].value,
                    self.slots[b.values[1] as usize].value,
                    self.slots[b.values[2] as usize].value,
                    self.slots[b.values[3] as usize].value,
                ],
            ),
            NV_PARAM_OVERRIDE_COLOR_RGBA => {
                let c = self.slots[b.values[0] as usize].color;
                NvParamOverride::color_rgba(
                    b.node,
                    b.key,
                    [
                        f32::from(c.r) / 255.0,
                        f32::from(c.g) / 255.0,
                        f32::from(c.b) / 255.0,
                        f32::from(c.a) / 255.0,
                    ],
                )
            }
            NV_PARAM_OVERRIDE_I32 => {
                let raw = self.slots[b.values[0] as usize].value;
                let v = if raw.is_finite() {
                    f64::from(raw)
                        .round()
                        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
                } else {
                    0
                };
                NvParamOverride::i32(b.node, b.key, v)
            }
            _ => NvParamOverride::default(),
        };
        ov.sanitized()
    }

    /// Returns `true` when `id` or any upstream slot in its derived chain currently has an active
    /// animation or decaying drag velocity.
    #[inline]
    pub(super) fn is_value_animating(&self, mut id: MotionValueId) -> bool {
        let mut steps = 0usize;
        while steps < MAX_ANIM_WALK_DEPTH {
            let Some(slot) = self.slots.get(id.index()).filter(|s| s.live) else {
                return false;
            };
            if slot.anim.is_some() {
                return true;
            }
            if matches!(slot.kind, ValueKind::Source) && slot.velocity != 0.0 {
                return true;
            }
            match slot.kind.source() {
                Some(src) => {
                    id = MotionValueId(src);
                    steps += 1;
                }
                None => return false,
            }
        }
        false
    }

    /// Emits one sanitized [`NvParamOverride`] per bound parameter in sorted `(node.raw(), key)`
    /// order (zero allocations).
    pub fn for_each_param_override(&self, mut emit: impl FnMut(NvParamOverride)) {
        for b in &self.param_bindings {
            emit(self.eval_param_binding(b));
        }
    }

    /// Appends every active [`NvParamOverride`] bound to `node` into `out` and returns `true` if
    /// any bound lane or upstream root currently has an active animation or decaying drag velocity.
    pub fn write_node_param_overrides(
        &self,
        node: NodeId,
        out: &mut Vec<NvParamOverride>,
    ) -> bool {
        let mut any_animating = false;
        for b in self.param_bindings_of(node) {
            out.push(self.eval_param_binding(b));
            if !any_animating {
                let lanes = lane_count_for_kind(b.kind);
                for &slot_idx in &b.values[..lanes] {
                    if self.is_value_animating(MotionValueId(slot_idx)) {
                        any_animating = true;
                        break;
                    }
                }
            }
        }
        any_animating
    }

    /// Calls `f` for every parameter binding whose active lane changed since the last parameter
    /// drain, then clears only the parameter-changed bit (channel-changed bits stay intact).
    pub fn drain_changed_params(&mut self, mut f: impl FnMut(NodeId, u64)) {
        for b in &self.param_bindings {
            let lanes = lane_count_for_kind(b.kind);
            if b.values[..lanes]
                .iter()
                .any(|&idx| (self.slots[idx as usize].changed_mask & CHANGED_PARAM) != 0)
            {
                f(b.node, b.key);
            }
        }
        for slot in &mut self.slots {
            slot.changed_mask &= !CHANGED_PARAM;
        }
    }

    /// Inspects BOTH channel bindings and parameter bindings before clearing any slot's changed
    /// flags, so a single `MotionValue` driving both a channel and a parameter notifies both.
    pub fn drain_changed_all(
        &mut self,
        mut on_channel: impl FnMut(NodeId, super::binding::MotionChannel),
        mut on_param: impl FnMut(NodeId, u64),
    ) {
        for b in &self.bindings {
            if (self.slots[b.value as usize].changed_mask & CHANGED_CHANNEL) != 0 {
                on_channel(b.node, b.channel);
            }
        }
        for b in &self.param_bindings {
            let lanes = lane_count_for_kind(b.kind);
            if b.values[..lanes]
                .iter()
                .any(|&idx| (self.slots[idx as usize].changed_mask & CHANGED_PARAM) != 0)
            {
                on_param(b.node, b.key);
            }
        }
        for slot in &mut self.slots {
            slot.changed_mask = 0;
        }
    }

    /// Calls `f` for every parameter binding released since the last drain.
    pub fn drain_released_params_with(&mut self, mut f: impl FnMut(NodeId, u64)) {
        for &(node, key) in &self.released_params {
            f(node, key);
        }
        self.released_params.clear();
    }

    /// Drains released parameter bindings into `out.settled_params` (deduplicated).
    pub fn drain_released_params(&mut self, out: &mut ScenePublishOverrides) {
        self.drain_released_params_with(|node, _| {
            push_unique(&mut out.settled_params, node);
        });
    }

    /// Routes every changed and released channel binding into `composite` / `paint` AND every
    /// changed or released parameter binding into `param_dirty` (never pushing param-only nodes
    /// into `composite` or `paint`), clearing `publish_dirty` (zero allocations once warm).
    #[cfg(feature = "compositor")]
    pub(crate) fn drain_dirty_tiers_with_params(
        &mut self,
        composite: &mut Vec<NodeId>,
        paint: &mut Vec<NodeId>,
        param_dirty: &mut Vec<NodeId>,
    ) {
        self.take_publish_dirty();
        self.drain_changed_all(
            |node, channel| super::binding::route_dirty_tier(channel, node, composite, paint),
            |node, _| push_unique(param_dirty, node),
        );
        self.drain_released_with(|node, channel| {
            super::binding::route_dirty_tier(channel, node, composite, paint);
        });
        self.drain_released_params_with(|node, _| push_unique(param_dirty, node));
    }
}

impl MotionValues {
    /// Returns a process-unique owner id for registering this arena's sampler on
    /// `ParamOverrideStore::global()` (`0` if the arena has been closed).
    #[inline]
    pub fn sampler_owner_id(&self) -> u64 {
        self.shared()
            .map_or(0, |shared| Arc::as_ptr(&shared) as usize as u64)
    }

    fn bind_param_lanes(
        &self,
        node: NodeId,
        key: u64,
        kind: u32,
        lanes: [(MotionValueId, u32); 4],
        same_arena: bool,
    ) -> bool {
        if !same_arena {
            return false;
        }
        let count = lane_count_for_kind(kind);
        if count == 0 {
            return false;
        }
        self.with_arena(|a| {
            if !(0..count).all(|i| a.is_live(lanes[i].0, lanes[i].1)) {
                return false;
            }
            a.bind_param(
                node,
                key,
                kind,
                [lanes[0].0, lanes[1].0, lanes[2].0, lanes[3].0],
            )
        })
    }

    /// Binds a scalar `f32` motion value to `(node, key)` (`NV_PARAM_OVERRIDE_F32`).
    pub fn bind_param_f32(&self, node: NodeId, key: u64, value: MotionValue<f32>) -> bool {
        let zero = (MotionValueId(0), 0);
        self.bind_param_lanes(
            node,
            key,
            NV_PARAM_OVERRIDE_F32,
            [(value.id(), value.generation()), zero, zero, zero],
            value.values() == *self,
        )
    }

    /// Binds two scalar `f32` motion values to `(node, key)` (`NV_PARAM_OVERRIDE_VEC2`).
    pub fn bind_param_vec2(
        &self,
        node: NodeId,
        key: u64,
        x: MotionValue<f32>,
        y: MotionValue<f32>,
    ) -> bool {
        let zero = (MotionValueId(0), 0);
        self.bind_param_lanes(
            node,
            key,
            NV_PARAM_OVERRIDE_VEC2,
            [(x.id(), x.generation()), (y.id(), y.generation()), zero, zero],
            x.values() == *self && y.values() == *self,
        )
    }

    /// Binds three scalar `f32` motion values to `(node, key)` (`NV_PARAM_OVERRIDE_VEC3`).
    pub fn bind_param_vec3(
        &self,
        node: NodeId,
        key: u64,
        x: MotionValue<f32>,
        y: MotionValue<f32>,
        z: MotionValue<f32>,
    ) -> bool {
        let zero = (MotionValueId(0), 0);
        self.bind_param_lanes(
            node,
            key,
            NV_PARAM_OVERRIDE_VEC3,
            [
                (x.id(), x.generation()),
                (y.id(), y.generation()),
                (z.id(), z.generation()),
                zero,
            ],
            x.values() == *self && y.values() == *self && z.values() == *self,
        )
    }

    /// Binds four scalar `f32` motion values to `(node, key)` (`NV_PARAM_OVERRIDE_VEC4`).
    pub fn bind_param_vec4(
        &self,
        node: NodeId,
        key: u64,
        x: MotionValue<f32>,
        y: MotionValue<f32>,
        z: MotionValue<f32>,
        w: MotionValue<f32>,
    ) -> bool {
        self.bind_param_lanes(
            node,
            key,
            NV_PARAM_OVERRIDE_VEC4,
            [
                (x.id(), x.generation()),
                (y.id(), y.generation()),
                (z.id(), z.generation()),
                (w.id(), w.generation()),
            ],
            x.values() == *self
                && y.values() == *self
                && z.values() == *self
                && w.values() == *self,
        )
    }

    /// Binds a `ColorRgba` motion value to `(node, key)` (`NV_PARAM_OVERRIDE_COLOR_RGBA`).
    pub fn bind_param_color(
        &self,
        node: NodeId,
        key: u64,
        value: MotionValue<ColorRgba>,
    ) -> bool {
        let zero = (MotionValueId(0), 0);
        self.bind_param_lanes(
            node,
            key,
            NV_PARAM_OVERRIDE_COLOR_RGBA,
            [(value.id(), value.generation()), zero, zero, zero],
            value.values() == *self,
        )
    }

    /// Binds a scalar `f32` motion value (rounded and clamped to `i32`) to `(node, key)`
    /// (`NV_PARAM_OVERRIDE_I32`).
    pub fn bind_param_i32(&self, node: NodeId, key: u64, value: MotionValue<f32>) -> bool {
        let zero = (MotionValueId(0), 0);
        self.bind_param_lanes(
            node,
            key,
            NV_PARAM_OVERRIDE_I32,
            [(value.id(), value.generation()), zero, zero, zero],
            value.values() == *self,
        )
    }

    /// Removes `node`'s parameter binding for `key`.
    pub fn unbind_param_key(&self, node: NodeId, key: u64) {
        self.with_arena(|a| a.unbind_param(node, key));
    }

    /// Removes `node`'s parameter binding for `key` only while its active lanes still match
    /// `expected_ids`.
    pub fn unbind_param_values(
        &self,
        node: NodeId,
        key: u64,
        expected_ids: [MotionValueId; 4],
    ) {
        self.with_arena(|a| a.unbind_param_values(node, key, expected_ids));
    }

    #[cfg(feature = "view")]
    pub(crate) fn bind_param_checked(
        &self,
        node: NodeId,
        key: u64,
        kind: u32,
        lanes: [(MotionValueId, u32); 4],
    ) -> bool {
        self.bind_param_lanes(node, key, kind, lanes, true)
    }

    #[cfg(feature = "view")]
    pub(crate) fn unbind_param_checked(
        &self,
        node: NodeId,
        key: u64,
        kind: u32,
        expected: [(MotionValueId, u32); 4],
    ) {
        self.with_arena(|a| a.unbind_param_checked(node, key, kind, expected));
    }
}
