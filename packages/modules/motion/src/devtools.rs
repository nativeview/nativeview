//! Opt-in DevTools Timeline animation inspection helpers (`devtools` feature).

use nativeview_engine::devtools::ActiveAnimationInfo;
use nativeview_store::NodeId;

use crate::clock::{MotionClock, MotionKey, MotionTrack};
use crate::engine::NodeChannels;
use crate::table::TransitionProperty;

fn prop_label(prop: TransitionProperty) -> &'static str {
    match prop {
        TransitionProperty::All => "all",
        TransitionProperty::Opacity => "opacity",
        TransitionProperty::BackgroundColor => "background",
        TransitionProperty::Color => "color",
        TransitionProperty::BorderColor => "border-color",
        TransitionProperty::BorderRadius => "border-radius",
        TransitionProperty::Transform => "transform",
        TransitionProperty::Width => "width",
        TransitionProperty::Height => "height",
        TransitionProperty::Padding => "padding",
        TransitionProperty::Gap => "gap",
        TransitionProperty::Inset => "inset",
        TransitionProperty::CornerShape => "corner-shape",
        TransitionProperty::Filter => "filter",
        TransitionProperty::BackdropFilter => "backdrop-filter",
    }
}

/// Appends every active track in `clock` as an [`ActiveAnimationInfo`] entry.
pub(crate) fn collect_clock_animations(clock: &MotionClock, out: &mut Vec<ActiveAnimationInfo>) {
    clock.for_each_active_track(|key, track| {
        let (node_id, label) = match *key {
            MotionKey::Node(id, prop) => (id.raw(), prop_label(prop).to_owned()),
            MotionKey::Named(hash) => (0, format!("track:0x{:08x}", hash.0)),
        };
        let (progress, current_value, target_value, settled) = match *track {
            MotionTrack::Timed(t) => (t.progress().clamp(0.0, 1.0), t.value, t.to, t.is_settled()),
            MotionTrack::Spring { spec, state } => {
                let settled = state.is_settled(&spec);
                let dist = (state.target - state.value).abs();
                let progress = if settled {
                    1.0
                } else {
                    (1.0 / (1.0 + dist * 0.25)).clamp(0.05, 0.98)
                };
                (progress, state.value, state.target, settled)
            }
        };
        out.push(ActiveAnimationInfo {
            node_id,
            label,
            progress,
            current_value,
            target_value,
            settled,
        });
    });
}

/// Appends every active channel animation in `channels` for `node` into `out`.
pub(crate) fn collect_node_channels_animations(
    node: NodeId,
    channels: &NodeChannels,
    out: &mut Vec<ActiveAnimationInfo>,
) {
    let nid = node.raw();
    if let Some(a) = channels.opacity {
        out.push(ActiveAnimationInfo {
            node_id: nid,
            label: "opacity".to_owned(),
            progress: a.progress(),
            current_value: a.current(),
            target_value: a.target(),
            settled: false,
        });
    }
    if let Some(a) = channels.border_radius {
        out.push(ActiveAnimationInfo {
            node_id: nid,
            label: "border-radius".to_owned(),
            progress: a.progress(),
            current_value: a.current(),
            target_value: a.target(),
            settled: false,
        });
    }
    if let Some(a) = channels.background {
        out.push(ActiveAnimationInfo {
            node_id: nid,
            label: "background".to_owned(),
            progress: a.progress(),
            current_value: a.progress(),
            target_value: 1.0,
            settled: false,
        });
    }
    if let Some(a) = channels.border_color {
        out.push(ActiveAnimationInfo {
            node_id: nid,
            label: "border-color".to_owned(),
            progress: a.progress(),
            current_value: a.progress(),
            target_value: 1.0,
            settled: false,
        });
    }
    if let Some(a) = channels.text_color {
        out.push(ActiveAnimationInfo {
            node_id: nid,
            label: "color".to_owned(),
            progress: a.progress(),
            current_value: a.progress(),
            target_value: 1.0,
            settled: false,
        });
    }
    if let Some(a) = channels.transform {
        out.push(ActiveAnimationInfo {
            node_id: nid,
            label: "transform".to_owned(),
            progress: a.progress(),
            current_value: a.progress(),
            target_value: 1.0,
            settled: false,
        });
    }
    if let Some(a) = channels.filter {
        let p = a.progress().progress();
        out.push(ActiveAnimationInfo {
            node_id: nid,
            label: "filter".to_owned(),
            progress: p,
            current_value: p,
            target_value: 1.0,
            settled: false,
        });
    }
    if let Some(a) = channels.backdrop_filter {
        let p = a.progress().progress();
        out.push(ActiveAnimationInfo {
            node_id: nid,
            label: "backdrop-filter".to_owned(),
            progress: p,
            current_value: p,
            target_value: 1.0,
            settled: false,
        });
    }
}
