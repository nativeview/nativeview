//! Pure value conversions between `crate::spec` wire types and core `nativeview-gestures` types.

use nativeview_abi::{NvGesturePhase, NvModStatus, NvTrackpadPhase};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{
    GestureState, PointerPhase as CorePointerPhase, TrackpadGestureKind,
};
use nativeview_engine::tracker::PointerType;

use crate::spec::{
    Composition as SpecComposition, FrameDemand, GestureCommandAction, GestureOutcome,
    GesturePhase, GestureRecognizerState, GestureRelation, GestureSpecNode,
    LongPressConfig as SpecLongPressConfig, ManualConfig as SpecManualConfig,
    OffsetRange as SpecOffsetRange, PanConfig as SpecPanConfig, PinchConfig as SpecPinchConfig,
    PointerFilter as SpecPointerFilter, PointerKind, PointerPhase,
    RelationKind as SpecRelationKind, RotateConfig as SpecRotateConfig,
    SwipeConfig as SpecSwipeConfig, TapConfig as SpecTapConfig, TrackpadKind, TrackpadPhase,
    TreePriority as SpecTreePriority,
};
use crate::{
    ButtonMask, CommandAction, Composition, GestureEvent, GestureHandle, GestureSpec,
    LongPressConfig, ManualConfig, NodeGestures, OffsetRange, PanConfig, PinchConfig,
    PointerFilter, PointerKinds, RelationKind, RotateConfig, SwipeConfig, SwipeDirection,
    TapConfig, TreePriority,
};

#[inline]
pub(crate) fn to_pointer_type(k: PointerKind) -> PointerType {
    match k {
        PointerKind::Mouse => PointerType::Mouse,
        PointerKind::Pen => PointerType::Pen,
        PointerKind::Touch => PointerType::Touch,
    }
}

#[inline]
pub(crate) fn from_pointer_type(k: PointerType) -> PointerKind {
    match k {
        PointerType::Mouse => PointerKind::Mouse,
        PointerType::Pen => PointerKind::Pen,
        PointerType::Touch => PointerKind::Touch,
    }
}

#[inline]
pub(crate) fn to_pointer_phase(p: PointerPhase) -> CorePointerPhase {
    match p {
        PointerPhase::Down => CorePointerPhase::Down,
        PointerPhase::Move => CorePointerPhase::Move,
        PointerPhase::Up => CorePointerPhase::Up,
        PointerPhase::Cancel => CorePointerPhase::Cancel,
        PointerPhase::Leave => CorePointerPhase::Leave,
    }
}

#[inline]
pub(crate) fn to_trackpad_kind(k: TrackpadKind) -> TrackpadGestureKind {
    match k {
        TrackpadKind::Magnify => TrackpadGestureKind::Magnify,
        TrackpadKind::Rotate => TrackpadGestureKind::Rotate,
    }
}

#[inline]
pub(crate) fn to_trackpad_phase(p: TrackpadPhase) -> NvTrackpadPhase {
    match p {
        TrackpadPhase::Began => NvTrackpadPhase::Began,
        TrackpadPhase::Changed => NvTrackpadPhase::Changed,
        TrackpadPhase::Ended => NvTrackpadPhase::Ended,
        TrackpadPhase::Cancelled => NvTrackpadPhase::Cancelled,
    }
}

#[inline]
pub(crate) fn from_gesture_phase(p: NvGesturePhase) -> GesturePhase {
    match p {
        NvGesturePhase::Undetermined => GesturePhase::Undetermined,
        NvGesturePhase::Began => GesturePhase::Began,
        NvGesturePhase::Active => GesturePhase::Active,
        NvGesturePhase::Update => GesturePhase::Update,
        NvGesturePhase::End => GesturePhase::End,
        NvGesturePhase::Failed => GesturePhase::Failed,
        NvGesturePhase::Cancelled => GesturePhase::Cancelled,
    }
}

#[inline]
pub(crate) fn from_gesture_state(s: GestureState) -> GestureRecognizerState {
    match s {
        GestureState::Undetermined => GestureRecognizerState::Undetermined,
        GestureState::Began => GestureRecognizerState::Began,
        GestureState::Active => GestureRecognizerState::Active,
        GestureState::End => GestureRecognizerState::End,
        GestureState::Failed => GestureRecognizerState::Failed,
        GestureState::Cancelled => GestureRecognizerState::Cancelled,
    }
}

#[inline]
pub(crate) fn from_tick_demand(d: TickDemand) -> FrameDemand {
    match d {
        TickDemand::Idle => FrameDemand::Idle,
        TickDemand::NextFrame => FrameDemand::NextFrame,
        TickDemand::AfterMs(delay_ms) => FrameDemand::AfterMs {
            delay_ms: u64::from(delay_ms),
        },
    }
}

#[inline]
pub(crate) fn to_command_action(a: GestureCommandAction) -> CommandAction {
    match a {
        GestureCommandAction::Begin => CommandAction::Begin,
        GestureCommandAction::Activate => CommandAction::Activate,
        GestureCommandAction::Fail => CommandAction::Fail,
        GestureCommandAction::End => CommandAction::End,
    }
}

#[inline]
fn to_pointer_filter(f: SpecPointerFilter) -> PointerFilter {
    let kinds = PointerKinds::from_bits_truncate(f.pointer_kinds_mask as u8);
    let buttons = ButtonMask::from_bits_truncate(f.button_mask as u8);
    PointerFilter {
        kinds: if kinds.is_empty() { PointerKinds::ALL } else { kinds },
        buttons: if buttons.is_empty() { ButtonMask::PRIMARY } else { buttons },
        min_pointers: if f.min_pointers == 0 { 1 } else { f.min_pointers.min(10) as u8 },
        max_pointers: if f.max_pointers == 0 { 10 } else { f.max_pointers.min(10) as u8 },
    }
}

#[inline]
fn to_offset_range(r: SpecOffsetRange) -> OffsetRange {
    OffsetRange::new(r.min, r.max)
}

#[inline]
fn to_composition(c: SpecComposition) -> Composition {
    match c {
        SpecComposition::Simultaneous => Composition::Simultaneous,
        SpecComposition::Exclusive => Composition::Exclusive,
        SpecComposition::Race => Composition::Race,
        SpecComposition::Sequenced => Composition::Sequenced,
    }
}

#[inline]
fn to_relation_kind(k: SpecRelationKind) -> RelationKind {
    match k {
        SpecRelationKind::SimultaneousWith => RelationKind::SimultaneousWith,
        SpecRelationKind::RequireToFail => RelationKind::RequireToFail,
        SpecRelationKind::Blocks => RelationKind::Blocks,
    }
}

#[inline]
fn to_tree_priority(p: SpecTreePriority) -> TreePriority {
    match p {
        SpecTreePriority::Default => TreePriority::Default,
        SpecTreePriority::High => TreePriority::High,
        SpecTreePriority::Simultaneous => TreePriority::Simultaneous,
    }
}

fn attach_handle_and_relations(
    mut spec: GestureSpec,
    handle_id: u32,
    relations: Vec<GestureRelation>,
) -> GestureSpec {
    if handle_id != 0 {
        spec = spec.handle(GestureHandle::from_raw(handle_id));
    }
    for rel in relations {
        let target = GestureHandle::from_raw(rel.target_handle_id);
        spec = match to_relation_kind(rel.kind) {
            RelationKind::SimultaneousWith => spec.simultaneous_with(target),
            RelationKind::RequireToFail => spec.require_to_fail(target),
            RelationKind::Blocks => spec.blocks(target),
        };
    }
    spec
}

fn build_gesture_spec(node: GestureSpecNode) -> Result<GestureSpec, NvModStatus> {
    match node {
        GestureSpecNode::Tap { config, handle_id, relations } => {
            let SpecTapConfig {
                count, max_duration_ms, max_delay_ms, max_distance_dp, max_spacing_dp, filter,
            } = config;
            let mut cfg = TapConfig::new()
                .count(if count == 0 { 1 } else { count.min(u8::MAX as u32) as u8 })
                .max_duration_ms(max_duration_ms)
                .max_delay_ms(max_delay_ms)
                .max_distance_dp(max_distance_dp);
            cfg.max_spacing_dp = max_spacing_dp;
            cfg.pointers = to_pointer_filter(filter);
            Ok(attach_handle_and_relations(GestureSpec::tap(cfg), handle_id, relations))
        }
        GestureSpecNode::LongPress { config, handle_id, relations } => {
            let SpecLongPressConfig { min_duration_ms, max_distance_dp, filter } = config;
            let mut cfg = LongPressConfig::new()
                .min_duration_ms(min_duration_ms)
                .max_distance_dp(max_distance_dp);
            cfg.pointers = to_pointer_filter(filter);
            Ok(attach_handle_and_relations(GestureSpec::long_press(cfg), handle_id, relations))
        }
        GestureSpecNode::Pan { config, handle_id, relations } => {
            let SpecPanConfig {
                min_distance_dp, active_offset_x, active_offset_y, fail_offset_x, fail_offset_y,
                activate_after_long_press_ms, manual_activation, filter,
            } = config;
            let mut cfg = PanConfig::new()
                .min_distance_dp(min_distance_dp)
                .manual_activation(manual_activation);
            if let Some(r) = active_offset_x { cfg = cfg.active_offset_x(to_offset_range(r)); }
            if let Some(r) = active_offset_y { cfg = cfg.active_offset_y(to_offset_range(r)); }
            if let Some(r) = fail_offset_x { cfg = cfg.fail_offset_x(to_offset_range(r)); }
            if let Some(r) = fail_offset_y { cfg = cfg.fail_offset_y(to_offset_range(r)); }
            if let Some(ms) = activate_after_long_press_ms {
                cfg = cfg.activate_after_long_press_ms(ms);
            }
            cfg.pointers = to_pointer_filter(filter);
            Ok(attach_handle_and_relations(GestureSpec::pan(cfg), handle_id, relations))
        }
        GestureSpecNode::Swipe { config, handle_id, relations } => {
            let SpecSwipeConfig {
                directions_mask, min_velocity_dp_s, min_distance_dp, max_duration_ms, filter,
            } = config;
            let dirs = SwipeDirection::from_bits_truncate(directions_mask as u8);
            let mut cfg = SwipeConfig::new(dirs)
                .min_velocity_dp_s(min_velocity_dp_s)
                .min_distance_dp(min_distance_dp)
                .max_duration_ms(max_duration_ms);
            cfg.pointers = to_pointer_filter(filter);
            Ok(attach_handle_and_relations(GestureSpec::swipe(cfg), handle_id, relations))
        }
        GestureSpecNode::Pinch { config, handle_id, relations } => {
            let SpecPinchConfig { min_span_dp, scale_slop, allow_trackpad } = config;
            let cfg = PinchConfig {
                min_span_dp: if min_span_dp == 0.0 { 8.0 } else { min_span_dp },
                scale_slop: if scale_slop == 0.0 { 0.04 } else { scale_slop },
                allow_trackpad,
            };
            Ok(attach_handle_and_relations(GestureSpec::pinch(cfg), handle_id, relations))
        }
        GestureSpecNode::Rotate { config, handle_id, relations } => {
            let SpecRotateConfig { min_span_dp, rotation_slop_rad, allow_trackpad } = config;
            let cfg = RotateConfig {
                min_span_dp: if min_span_dp == 0.0 { 8.0 } else { min_span_dp },
                rotation_slop_rad: if rotation_slop_rad == 0.0 { 0.08 } else { rotation_slop_rad },
                allow_trackpad,
            };
            Ok(attach_handle_and_relations(GestureSpec::rotate(cfg), handle_id, relations))
        }
        GestureSpecNode::Manual { config, handle_id, relations } => {
            let SpecManualConfig { filter } = config;
            let cfg = ManualConfig { pointers: to_pointer_filter(filter) };
            Ok(attach_handle_and_relations(GestureSpec::manual(cfg), handle_id, relations))
        }
        GestureSpecNode::Group { composition, children, handle_id, relations } => {
            if children.is_empty() {
                return Err(NvModStatus::InvalidArg);
            }
            let built: Vec<GestureSpec> = children
                .into_iter()
                .map(build_gesture_spec)
                .collect::<Result<Vec<_>, _>>()?;
            let group = match to_composition(composition) {
                Composition::Simultaneous => GestureSpec::simultaneous(built),
                Composition::Exclusive => GestureSpec::exclusive(built),
                Composition::Race => GestureSpec::race(built),
                Composition::Sequenced => GestureSpec::sequenced(built),
            };
            Ok(attach_handle_and_relations(group, handle_id, relations))
        }
    }
}

pub(crate) fn compile_node_gestures(
    priority: SpecTreePriority,
    spec: GestureSpecNode,
) -> Result<crate::GestureTableValue, NvModStatus> {
    let built = build_gesture_spec(spec)?;
    let ng = match to_tree_priority(priority) {
        TreePriority::Default => NodeGestures::new().gesture(built),
        TreePriority::High => NodeGestures::new().high_priority_gesture(built),
        TreePriority::Simultaneous => NodeGestures::new().simultaneous_gesture(built),
    };
    ng.compile().map_err(|_| NvModStatus::InvalidArg)
}

pub(crate) fn from_gesture_event(target: u32, slot: u32, ev: GestureEvent) -> Option<GestureOutcome> {
    Some(match ev {
        GestureEvent::Tap(e) => GestureOutcome::Tap {
            target, slot,
            phase: from_gesture_phase(e.common.phase),
            x: e.common.x, y: e.common.y,
            pointer_count: u32::from(e.common.pointer_count),
            timestamp_us: e.common.timestamp.0,
            tap_count: e.tap_count,
            pointer_kind: from_pointer_type(e.pointer_type),
            button: u32::from(e.button),
        },
        GestureEvent::LongPress(e) => GestureOutcome::LongPress {
            target, slot,
            phase: from_gesture_phase(e.common.phase),
            x: e.common.x, y: e.common.y,
            pointer_count: u32::from(e.common.pointer_count),
            timestamp_us: e.common.timestamp.0,
            duration_ms: e.duration_ms,
            pointer_kind: from_pointer_type(e.pointer_type),
        },
        GestureEvent::Pan(e) => GestureOutcome::Pan {
            target, slot,
            phase: from_gesture_phase(e.common.phase),
            x: e.common.x, y: e.common.y,
            pointer_count: u32::from(e.common.pointer_count),
            timestamp_us: e.common.timestamp.0,
            translation_x: e.translation_x, translation_y: e.translation_y,
            delta_x: e.delta_x, delta_y: e.delta_y,
            velocity_x: e.velocity_x, velocity_y: e.velocity_y,
        },
        GestureEvent::Swipe(e) => GestureOutcome::Swipe {
            target, slot,
            phase: from_gesture_phase(e.common.phase),
            x: e.common.x, y: e.common.y,
            pointer_count: u32::from(e.common.pointer_count),
            timestamp_us: e.common.timestamp.0,
            direction_bits: u32::from(e.direction.bits()),
            velocity_x: e.velocity_x, velocity_y: e.velocity_y,
        },
        GestureEvent::Pinch(e) => GestureOutcome::Pinch {
            target, slot,
            phase: from_gesture_phase(e.common.phase),
            x: e.common.x, y: e.common.y,
            pointer_count: u32::from(e.common.pointer_count),
            timestamp_us: e.common.timestamp.0,
            scale: e.scale, scale_delta: e.scale_delta, velocity: e.velocity,
        },
        GestureEvent::Rotate(e) => GestureOutcome::Rotate {
            target, slot,
            phase: from_gesture_phase(e.common.phase),
            x: e.common.x, y: e.common.y,
            pointer_count: u32::from(e.common.pointer_count),
            timestamp_us: e.common.timestamp.0,
            rotation_rad: e.rotation_rad,
            rotation_delta_rad: e.rotation_delta_rad,
            velocity_rad_s: e.velocity_rad_s,
        },
        GestureEvent::StateChange(e) => GestureOutcome::StateChange {
            target, slot,
            phase: from_gesture_phase(e.common.phase),
            x: e.common.x, y: e.common.y,
            pointer_count: u32::from(e.common.pointer_count),
            timestamp_us: e.common.timestamp.0,
            from_phase: from_gesture_phase(e.from),
            to_phase: from_gesture_phase(e.to),
            handle_id: e.handle.raw(),
        },
        GestureEvent::Custom(_) => return None,
    })
}
