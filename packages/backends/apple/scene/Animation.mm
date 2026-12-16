#import "Animation.h"

#import <nv/apple/support.h>

#include <algorithm>
#include <cmath>
#include <span>

namespace nv::apple {
namespace {

constexpr double kDegToRad = 3.14159265358979323846 / 180.0;

NSString *anim_key(uint32_t track_id) {
  return [NSString stringWithFormat:@"nv.anim.%u", track_id];
}

NSString *key_path_for_property(uint8_t prop) {
  switch (prop) {
    case NV_COMP_ANIM_PROP_TRANSLATE_X: return @"transform.translation.x";
    case NV_COMP_ANIM_PROP_TRANSLATE_Y: return @"transform.translation.y";
    case NV_COMP_ANIM_PROP_SCALE_X: return @"transform.scale.x";
    case NV_COMP_ANIM_PROP_SCALE_Y: return @"transform.scale.y";
    case NV_COMP_ANIM_PROP_ROTATE_DEG: return @"transform.rotation.z";
    case NV_COMP_ANIM_PROP_OPACITY: return @"opacity";
    case NV_COMP_ANIM_PROP_BACKGROUND: return @"backgroundColor";
    case NV_COMP_ANIM_PROP_BORDER_COLOR: return @"borderColor";
    case NV_COMP_ANIM_PROP_BORDER_RADIUS: return @"cornerRadius";
    default: return nil;
  }
}

bool is_color_property(uint8_t prop) {
  return prop == NV_COMP_ANIM_PROP_BACKGROUND || prop == NV_COMP_ANIM_PROP_BORDER_COLOR;
}

id anim_value(uint8_t prop, float value_f32, uint32_t value_rgba) {
  if (is_color_property(prop)) {
    return (__bridge id)color_from_rgba(value_rgba).CGColor;
  }
  if (prop == NV_COMP_ANIM_PROP_ROTATE_DEG) {
    return @(static_cast<double>(value_f32) * kDegToRad);
  }
  return @(value_f32);
}

CAMediaTimingFunction *timing_function(uint8_t kind, float x1, float y1, float x2, float y2) {
  switch (kind) {
    case NV_COMP_ANIM_EASING_LINEAR:
      return [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionLinear];
    case NV_COMP_ANIM_EASING_EASE:
      return [CAMediaTimingFunction functionWithControlPoints:0.25f :0.1f :0.25f :1.0f];
    case NV_COMP_ANIM_EASING_EASE_IN:
      return [CAMediaTimingFunction functionWithControlPoints:0.42f :0.0f :1.0f :1.0f];
    case NV_COMP_ANIM_EASING_EASE_OUT:
      return [CAMediaTimingFunction functionWithControlPoints:0.0f :0.0f :0.58f :1.0f];
    case NV_COMP_ANIM_EASING_EASE_IN_OUT:
      return [CAMediaTimingFunction functionWithControlPoints:0.42f :0.0f :0.58f :1.0f];
    case NV_COMP_ANIM_EASING_CUBIC_BEZIER:
      return [CAMediaTimingFunction functionWithControlPoints:x1 :y1 :x2 :y2];
    default:
      return [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionLinear];
  }
}

CAMediaTimingFillMode ca_fill_mode(uint8_t mode) {
  switch (mode) {
    case NV_COMP_ANIM_FILL_FORWARDS: return kCAFillModeForwards;
    case NV_COMP_ANIM_FILL_BACKWARDS: return kCAFillModeBackwards;
    case NV_COMP_ANIM_FILL_BOTH: return kCAFillModeBoth;
    default: return kCAFillModeRemoved;
  }
}

void apply_common_timing(CAAnimation *ca, const NvCompositorAnimation &anim, CALayer *layer) {
  const bool infinite = anim.iterations == 0.0f;
  const bool alternate = anim.direction == NV_COMP_ANIM_DIR_ALTERNATE ||
                         anim.direction == NV_COMP_ANIM_DIR_ALTERNATE_REVERSE;
  ca.autoreverses = alternate ? YES : NO;
  if (infinite) {
    ca.repeatCount = HUGE_VALF;
  } else {
    ca.repeatCount = alternate ? (anim.iterations * 0.5f) : anim.iterations;
  }
  ca.fillMode = ca_fill_mode(anim.fill_mode);
  const bool holds = anim.fill_mode == NV_COMP_ANIM_FILL_FORWARDS ||
                     anim.fill_mode == NV_COMP_ANIM_FILL_BOTH ||
                     anim.play_state == NV_COMP_ANIM_PLAY_PAUSED;
  ca.removedOnCompletion = holds ? NO : YES;

  if (anim.play_state == NV_COMP_ANIM_PLAY_PAUSED) {
    ca.speed = 0.0f;
    ca.timeOffset = std::max(0.0, static_cast<double>(anim.elapsed_ms - anim.delay_ms) / 1000.0);
  } else {
    ca.speed = 1.0f;
    const CFTimeInterval media_now = CACurrentMediaTime();
    const CFTimeInterval local_now =
        layer != nil ? [layer convertTime:media_now fromLayer:nil] : media_now;
    const CFTimeInterval now = (local_now > 0.0) ? local_now : media_now;
    ca.beginTime = now + (static_cast<double>(anim.delay_ms) - static_cast<double>(anim.elapsed_ms)) / 1000.0;
  }
}

CAAnimation *build_keyframe(const NvCompositorAnimation &anim,
                            NSString *keyPath,
                            std::span<const NvAnimKeyframe> all_kfs) {
  if (anim.keyframe_count < 2u) return nil;
  const size_t start = anim.keyframe_offset;
  const size_t count = anim.keyframe_count;
  if (start > all_kfs.size() || count > all_kfs.size() - start) return nil;
  const auto stops = all_kfs.subspan(start, count);
  const bool reverse = anim.direction == NV_COMP_ANIM_DIR_REVERSE ||
                       anim.direction == NV_COMP_ANIM_DIR_ALTERNATE_REVERSE;

  NSMutableArray *values = [NSMutableArray arrayWithCapacity:count];
  NSMutableArray<NSNumber *> *times = [NSMutableArray arrayWithCapacity:count];
  NSMutableArray<CAMediaTimingFunction *> *fns = [NSMutableArray arrayWithCapacity:count - 1u];

  for (size_t i = 0; i < count; ++i) {
    const NvAnimKeyframe &s = reverse ? stops[count - 1u - i] : stops[i];
    const float t = reverse ? (1.0f - s.offset) : s.offset;
    [values addObject:anim_value(anim.property, s.value_f32, s.value_rgba)];
    [times addObject:@(std::clamp(t, 0.0f, 1.0f))];
    if (i + 1u < count) {
      const NvAnimKeyframe &seg = reverse ? stops[count - 2u - i] : stops[i];
      [fns addObject:timing_function(seg.easing_kind, seg.bezier_x1, seg.bezier_y1, seg.bezier_x2, seg.bezier_y2)];
    }
  }

  CAKeyframeAnimation *kf = [CAKeyframeAnimation animationWithKeyPath:keyPath];
  kf.values = values;
  kf.keyTimes = times;
  kf.timingFunctions = fns;
  kf.duration = std::max(0.001, static_cast<double>(anim.duration_ms) / 1000.0);
  return kf;
}

CAAnimation *build_timed(const NvCompositorAnimation &anim, NSString *keyPath) {
  const bool reverse = anim.direction == NV_COMP_ANIM_DIR_REVERSE ||
                       anim.direction == NV_COMP_ANIM_DIR_ALTERNATE_REVERSE;
  CABasicAnimation *ba = [CABasicAnimation animationWithKeyPath:keyPath];
  id from_v = anim_value(anim.property, anim.from_f32, anim.from_rgba);
  id to_v = anim_value(anim.property, anim.to_f32, anim.to_rgba);
  ba.fromValue = reverse ? to_v : from_v;
  ba.toValue = reverse ? from_v : to_v;
  ba.duration = std::max(0.001, static_cast<double>(anim.duration_ms) / 1000.0);
  ba.timingFunction = timing_function(anim.easing_kind, anim.bezier_x1, anim.bezier_y1, anim.bezier_x2, anim.bezier_y2);
  return ba;
}

CAAnimation *build_spring(const NvCompositorAnimation &anim, NSString *keyPath) {
  CASpringAnimation *sp = [CASpringAnimation animationWithKeyPath:keyPath];
  sp.mass = std::max(1e-4f, anim.spring_mass);
  sp.stiffness = std::max(1e-4f, anim.spring_stiffness);
  sp.damping = std::max(0.0f, anim.spring_damping);
  sp.initialVelocity = anim.spring_initial_velocity;
  sp.fromValue = anim_value(anim.property, anim.from_f32, anim.from_rgba);
  sp.toValue = anim_value(anim.property, anim.to_f32, anim.to_rgba);
  sp.duration = std::max(0.001, static_cast<double>(sp.settlingDuration));
  return sp;
}

CAAnimation *build_ca_animation(const NvCompositorAnimation &anim,
                                std::span<const NvAnimKeyframe> all_kfs,
                                CALayer *layer) {
  NSString *keyPath = key_path_for_property(anim.property);
  if (keyPath == nil) return nil;
  CAAnimation *ca = nil;
  switch (anim.kind) {
    case NV_COMP_ANIM_KIND_KEYFRAME: ca = build_keyframe(anim, keyPath, all_kfs); break;
    case NV_COMP_ANIM_KIND_TIMED: ca = build_timed(anim, keyPath); break;
    case NV_COMP_ANIM_KIND_SPRING: ca = build_spring(anim, keyPath); break;
    default: return nil;
  }
  if (ca != nil) apply_common_timing(ca, anim, layer);
  return ca;
}

}  // namespace

void CompositorAnimApplier::sync(const nv::host::SceneReader &scene,
                                 const std::function<CALayer *(uint32_t node_id)> &layer_for_node) {
  sync(scene.compositor_animations(), scene.anim_keyframes(), layer_for_node);
}

void CompositorAnimApplier::sync(std::span<const NvCompositorAnimation> anims,
                                 std::span<const NvAnimKeyframe> all_kfs,
                                 const std::function<CALayer *(uint32_t node_id)> &layer_for_node) {
  if (anims.empty() && active_.empty()) return;
  const uint64_t stamp = ++sync_stamp_;

  for (const NvCompositorAnimation &anim : anims) {
    CALayer *layer = layer_for_node(anim.node_id);
    if (layer == nil) continue;
    auto &tracks = active_[anim.node_id];
    NSString *key = anim_key(anim.track_id);
    auto it = std::find_if(tracks.begin(), tracks.end(),
                           [&](const ActiveTrack &t) { return t.track_id == anim.track_id; });
    if (it != tracks.end() && it->generation == anim.generation && [layer animationForKey:key] != nil) {
      it->stamp = stamp;
      continue;
    }
    CAAnimation *ca = build_ca_animation(anim, all_kfs, layer);
    if (ca == nil) continue;
    [layer addAnimation:ca forKey:key];
    if (it != tracks.end()) {
      it->generation = anim.generation;
      it->stamp = stamp;
    } else {
      tracks.push_back(ActiveTrack{anim.track_id, anim.generation, stamp});
    }
  }

  for (auto node_it = active_.begin(); node_it != active_.end();) {
    auto &tracks = node_it->second;
    CALayer *layer = nil;
    bool looked_up = false;
    tracks.erase(std::remove_if(tracks.begin(), tracks.end(), [&](const ActiveTrack &t) {
                   if (t.stamp == stamp) return false;
                   if (!looked_up) {
                     layer = layer_for_node(node_it->first);
                     looked_up = true;
                   }
                   if (layer != nil) [layer removeAnimationForKey:anim_key(t.track_id)];
                   return true;
                 }),
                 tracks.end());
    node_it = tracks.empty() ? active_.erase(node_it) : std::next(node_it);
  }
}

void CompositorAnimApplier::remove_node(uint32_t node_id, CALayer *layer) {
  const auto it = active_.find(node_id);
  if (it == active_.end()) return;
  if (layer != nil) {
    for (const ActiveTrack &t : it->second) {
      [layer removeAnimationForKey:anim_key(t.track_id)];
    }
  }
  active_.erase(it);
}

void CompositorAnimApplier::clear() {
  active_.clear();
}

}  // namespace nv::apple
