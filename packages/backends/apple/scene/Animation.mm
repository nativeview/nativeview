#import "Animation.h"

#import <nv/apple/support.h>
#include <nv/host/transform.hpp>

#include <algorithm>
#include <cmath>
#include <span>

namespace nv::apple {
namespace {

constexpr double kDegToRad = 3.14159265358979323846 / 180.0;
constexpr float kMaxRotateStepDeg = 15.0f;

NSString *anim_key(uint32_t track_id) {
  return [NSString stringWithFormat:@"nv.anim.%u", track_id];
}

bool needs_center_pivot_workaround(uint8_t prop, CALayer *layer) {
#if TARGET_OS_OSX
  if (prop != NV_COMP_ANIM_PROP_ROTATE_DEG &&
      prop != NV_COMP_ANIM_PROP_SCALE_X &&
      prop != NV_COMP_ANIM_PROP_SCALE_Y) {
    return false;
  }
  if (layer == nil) return false;
  const CGPoint a = layer.anchorPoint;
  return std::fabs(a.x - 0.5) > 1e-4 || std::fabs(a.y - 0.5) > 1e-4;
#else
  (void)prop;
  (void)layer;
  return false;
#endif
}

CGSize layer_box_size(CALayer *layer) {
  if (layer == nil) return CGSizeZero;
  CGSize sz = layer.bounds.size;
#if TARGET_OS_OSX
  if ((sz.width <= 0.0 || sz.height <= 0.0) && [layer.delegate isKindOfClass:[NSView class]]) {
    sz = ((NSView *)layer.delegate).frame.size;
  }
#endif
  return sz;
}

CATransform3D center_pivoted_transform(uint8_t prop, float value_f32, CALayer *layer) {
  const CGSize sz = layer_box_size(layer);
  const float w = static_cast<float>(sz.width);
  const float h = static_cast<float>(sz.height);
  nv::host::Transform2D tf;
  tf.origin_x = 0.5f;
  tf.origin_y = 0.5f;
  if (prop == NV_COMP_ANIM_PROP_ROTATE_DEG) {
    tf.rotate_deg = value_f32;
  } else if (prop == NV_COMP_ANIM_PROP_SCALE_X) {
    tf.scale_x = value_f32;
  } else if (prop == NV_COMP_ANIM_PROP_SCALE_Y) {
    tf.scale_y = value_f32;
  }
  const CGPoint a = layer != nil ? layer.anchorPoint : CGPointZero;
  const nv::host::Affine2D m = tf.matrix(w, h).about(static_cast<float>(a.x) * w, static_cast<float>(a.y) * h);
  CATransform3D t = CATransform3DIdentity;
  t.m11 = m.a;
  t.m12 = m.b;
  t.m21 = m.c;
  t.m22 = m.d;
  t.m41 = m.tx;
  t.m42 = m.ty;
  return t;
}

float eval_cubic_bezier(float x1, float y1, float x2, float y2, float x) {
  x = std::clamp(x, 0.0f, 1.0f);
  float t = x;
  for (int i = 0; i < 6; ++i) {
    const float u = 1.0f - t;
    const float bx = 3.0f * u * u * t * x1 + 3.0f * u * t * t * x2 + t * t * t;
    const float dx = 3.0f * u * u * x1 + 6.0f * u * t * (x2 - x1) + 3.0f * t * t * (1.0f - x2);
    if (std::fabs(dx) < 1e-6f) break;
    t = std::clamp(t - (bx - x) / dx, 0.0f, 1.0f);
  }
  const float u = 1.0f - t;
  return 3.0f * u * u * t * y1 + 3.0f * u * t * t * y2 + t * t * t;
}

float eval_easing(uint8_t kind, float x1, float y1, float x2, float y2, float x) {
  switch (kind) {
    case NV_COMP_ANIM_EASING_EASE: return eval_cubic_bezier(0.25f, 0.1f, 0.25f, 1.0f, x);
    case NV_COMP_ANIM_EASING_EASE_IN: return eval_cubic_bezier(0.42f, 0.0f, 1.0f, 1.0f, x);
    case NV_COMP_ANIM_EASING_EASE_OUT: return eval_cubic_bezier(0.0f, 0.0f, 0.58f, 1.0f, x);
    case NV_COMP_ANIM_EASING_EASE_IN_OUT: return eval_cubic_bezier(0.42f, 0.0f, 0.58f, 1.0f, x);
    case NV_COMP_ANIM_EASING_CUBIC_BEZIER: return eval_cubic_bezier(x1, y1, x2, y2, x);
    default: return std::clamp(x, 0.0f, 1.0f);
  }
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

CAAnimation *build_pivoted_rotate_keyframe(const NvCompositorAnimation &anim,
                                           std::span<const NvAnimKeyframe> all_kfs,
                                           CALayer *layer) {
  if (anim.keyframe_count < 2u) return nil;
  const size_t start = anim.keyframe_offset;
  const size_t count = anim.keyframe_count;
  if (start > all_kfs.size() || count > all_kfs.size() - start) return nil;
  const auto stops = all_kfs.subspan(start, count);
  const bool reverse = anim.direction == NV_COMP_ANIM_DIR_REVERSE ||
                       anim.direction == NV_COMP_ANIM_DIR_ALTERNATE_REVERSE;

  NSMutableArray<NSValue *> *values = [NSMutableArray array];
  NSMutableArray<NSNumber *> *times = [NSMutableArray array];
  NSMutableArray<CAMediaTimingFunction *> *fns = [NSMutableArray array];
  CAMediaTimingFunction *linear = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionLinear];

  for (size_t i = 0; i + 1u < count; ++i) {
    const NvAnimKeyframe &s0 = reverse ? stops[count - 1u - i] : stops[i];
    const NvAnimKeyframe &s1 = reverse ? stops[count - 2u - i] : stops[i + 1u];
    const NvAnimKeyframe &seg = reverse ? s1 : s0;
    const float t0 = std::clamp(reverse ? (1.0f - s0.offset) : s0.offset, 0.0f, 1.0f);
    const float t1 = std::clamp(reverse ? (1.0f - s1.offset) : s1.offset, 0.0f, 1.0f);
    const float a0 = s0.value_f32;
    const float a1 = s1.value_f32;
    const int steps = std::max(1, static_cast<int>(std::ceil(std::fabs(a1 - a0) / kMaxRotateStepDeg)));
    if (i == 0) {
      [values addObject:[NSValue valueWithCATransform3D:center_pivoted_transform(NV_COMP_ANIM_PROP_ROTATE_DEG, a0, layer)]];
      [times addObject:@(t0)];
    }
    if (steps == 1) {
      [values addObject:[NSValue valueWithCATransform3D:center_pivoted_transform(NV_COMP_ANIM_PROP_ROTATE_DEG, a1, layer)]];
      [times addObject:@(t1)];
      [fns addObject:timing_function(seg.easing_kind, seg.bezier_x1, seg.bezier_y1, seg.bezier_x2, seg.bezier_y2)];
    } else {
      for (int k = 1; k <= steps; ++k) {
        const float frac = static_cast<float>(k) / static_cast<float>(steps);
        const float eased = eval_easing(seg.easing_kind, seg.bezier_x1, seg.bezier_y1, seg.bezier_x2, seg.bezier_y2, frac);
        const float deg = a0 + (a1 - a0) * eased;
        [values addObject:[NSValue valueWithCATransform3D:center_pivoted_transform(NV_COMP_ANIM_PROP_ROTATE_DEG, deg, layer)]];
        [times addObject:@(t0 + (t1 - t0) * frac)];
        [fns addObject:linear];
      }
    }
  }

  CAKeyframeAnimation *kf = [CAKeyframeAnimation animationWithKeyPath:@"transform"];
  kf.additive = YES;
  kf.values = values;
  kf.keyTimes = times;
  kf.timingFunctions = fns;
  kf.duration = std::max(0.001, static_cast<double>(anim.duration_ms) / 1000.0);
  return kf;
}

CAAnimation *build_pivoted_rotate_timed(const NvCompositorAnimation &anim, CALayer *layer) {
  const bool reverse = anim.direction == NV_COMP_ANIM_DIR_REVERSE ||
                       anim.direction == NV_COMP_ANIM_DIR_ALTERNATE_REVERSE;
  const float from_deg = reverse ? anim.to_f32 : anim.from_f32;
  const float to_deg = reverse ? anim.from_f32 : anim.to_f32;
  const float delta_start = from_deg - to_deg;
  const int steps = std::max(2, static_cast<int>(std::ceil(std::fabs(delta_start) / kMaxRotateStepDeg)));

  NSMutableArray<NSValue *> *values = [NSMutableArray arrayWithCapacity:static_cast<NSUInteger>(steps + 1)];
  NSMutableArray<NSNumber *> *times = [NSMutableArray arrayWithCapacity:static_cast<NSUInteger>(steps + 1)];
  for (int k = 0; k <= steps; ++k) {
    const float frac = static_cast<float>(k) / static_cast<float>(steps);
    const float eased = eval_easing(anim.easing_kind, anim.bezier_x1, anim.bezier_y1, anim.bezier_x2, anim.bezier_y2, frac);
    const float deg = delta_start * (1.0f - eased);
    [values addObject:[NSValue valueWithCATransform3D:center_pivoted_transform(NV_COMP_ANIM_PROP_ROTATE_DEG, deg, layer)]];
    [times addObject:@(frac)];
  }
  CAKeyframeAnimation *kf = [CAKeyframeAnimation animationWithKeyPath:@"transform"];
  kf.additive = YES;
  kf.values = values;
  kf.keyTimes = times;
  kf.duration = std::max(0.001, static_cast<double>(anim.duration_ms) / 1000.0);
  return kf;
}

CAAnimation *build_pivoted_rotate_spring(const NvCompositorAnimation &anim, CALayer *layer) {
  const double mass = std::max(1e-4, static_cast<double>(anim.spring_mass));
  const double stiffness = std::max(1e-4, static_cast<double>(anim.spring_stiffness));
  const double damping = std::max(0.0, static_cast<double>(anim.spring_damping));
  const double dur = std::max(0.05, static_cast<double>(anim.duration_ms) / 1000.0);
  const int steps = std::clamp(static_cast<int>(std::ceil(dur * 60.0)), 12, 180);
  const double dt = dur / static_cast<double>(steps);
  const double delta = static_cast<double>(anim.to_f32 - anim.from_f32);
  double x = -delta;  // relative to `to_f32` (already on `layer.transform`)
  double v = static_cast<double>(anim.spring_initial_velocity) * delta;

  NSMutableArray<NSValue *> *values = [NSMutableArray arrayWithCapacity:static_cast<NSUInteger>(steps + 1)];
  NSMutableArray<NSNumber *> *times = [NSMutableArray arrayWithCapacity:static_cast<NSUInteger>(steps + 1)];
  for (int k = 0; k <= steps; ++k) {
    const float deg = (k == steps) ? 0.0f : static_cast<float>(x);
    [values addObject:[NSValue valueWithCATransform3D:center_pivoted_transform(NV_COMP_ANIM_PROP_ROTATE_DEG, deg, layer)]];
    [times addObject:@(static_cast<double>(k) / static_cast<double>(steps))];
    // Substep semi-implicit Euler for stability on stiff springs.
    constexpr int kSub = 4;
    const double h = dt / kSub;
    for (int s = 0; s < kSub; ++s) {
      const double a = (-stiffness * x - damping * v) / mass;
      v += a * h;
      x += v * h;
    }
  }
  CAKeyframeAnimation *kf = [CAKeyframeAnimation animationWithKeyPath:@"transform"];
  kf.additive = YES;
  kf.values = values;
  kf.keyTimes = times;
  kf.duration = dur;
  return kf;
}

CAAnimation *build_pivoted_scale(const NvCompositorAnimation &anim,
                                 std::span<const NvAnimKeyframe> all_kfs,
                                 CALayer *layer) {
  if (anim.kind == NV_COMP_ANIM_KIND_KEYFRAME) {
    if (anim.keyframe_count < 2u) return nil;
    const size_t start = anim.keyframe_offset;
    const size_t count = anim.keyframe_count;
    if (start > all_kfs.size() || count > all_kfs.size() - start) return nil;
    const auto stops = all_kfs.subspan(start, count);
    const bool reverse = anim.direction == NV_COMP_ANIM_DIR_REVERSE ||
                         anim.direction == NV_COMP_ANIM_DIR_ALTERNATE_REVERSE;
    NSMutableArray<NSValue *> *values = [NSMutableArray arrayWithCapacity:count];
    NSMutableArray<NSNumber *> *times = [NSMutableArray arrayWithCapacity:count];
    NSMutableArray<CAMediaTimingFunction *> *fns = [NSMutableArray arrayWithCapacity:count - 1u];
    for (size_t i = 0; i < count; ++i) {
      const NvAnimKeyframe &s = reverse ? stops[count - 1u - i] : stops[i];
      const float t = reverse ? (1.0f - s.offset) : s.offset;
      [values addObject:[NSValue valueWithCATransform3D:center_pivoted_transform(anim.property, s.value_f32, layer)]];
      [times addObject:@(std::clamp(t, 0.0f, 1.0f))];
      if (i + 1u < count) {
        const NvAnimKeyframe &seg = reverse ? stops[count - 2u - i] : stops[i];
        [fns addObject:timing_function(seg.easing_kind, seg.bezier_x1, seg.bezier_y1, seg.bezier_x2, seg.bezier_y2)];
      }
    }
    CAKeyframeAnimation *kf = [CAKeyframeAnimation animationWithKeyPath:@"transform"];
    kf.additive = YES;
    kf.values = values;
    kf.keyTimes = times;
    kf.timingFunctions = fns;
    kf.duration = std::max(0.001, static_cast<double>(anim.duration_ms) / 1000.0);
    return kf;
  }

  const bool reverse = anim.direction == NV_COMP_ANIM_DIR_REVERSE ||
                       anim.direction == NV_COMP_ANIM_DIR_ALTERNATE_REVERSE;
  const float from_s = reverse ? anim.to_f32 : anim.from_f32;
  const float to_s = reverse ? anim.from_f32 : anim.to_f32;
  const bool can_additive = std::fabs(to_s) > 1e-4f;
  NSValue *from_v = [NSValue valueWithCATransform3D:center_pivoted_transform(
      anim.property, can_additive ? (from_s / to_s) : from_s, layer)];
  NSValue *to_v = [NSValue valueWithCATransform3D:can_additive
      ? CATransform3DIdentity
      : center_pivoted_transform(anim.property, to_s, layer)];

  if (anim.kind == NV_COMP_ANIM_KIND_SPRING) {
    CASpringAnimation *sp = [CASpringAnimation animationWithKeyPath:@"transform"];
    sp.additive = can_additive ? YES : NO;
    sp.mass = std::max(1e-4f, anim.spring_mass);
    sp.stiffness = std::max(1e-4f, anim.spring_stiffness);
    sp.damping = std::max(0.0f, anim.spring_damping);
    sp.initialVelocity = anim.spring_initial_velocity;
    sp.fromValue = from_v;
    sp.toValue = to_v;
    sp.duration = std::max(0.001, static_cast<double>(sp.settlingDuration));
    return sp;
  }
  CABasicAnimation *ba = [CABasicAnimation animationWithKeyPath:@"transform"];
  ba.additive = can_additive ? YES : NO;
  ba.fromValue = from_v;
  ba.toValue = to_v;
  ba.duration = std::max(0.001, static_cast<double>(anim.duration_ms) / 1000.0);
  ba.timingFunction = timing_function(anim.easing_kind, anim.bezier_x1, anim.bezier_y1, anim.bezier_x2, anim.bezier_y2);
  return ba;
}

CAAnimation *build_ca_animation(const NvCompositorAnimation &anim,
                                std::span<const NvAnimKeyframe> all_kfs,
                                CALayer *layer) {
  CAAnimation *ca = nil;
  if (needs_center_pivot_workaround(anim.property, layer)) {
    if (anim.property == NV_COMP_ANIM_PROP_ROTATE_DEG) {
      switch (anim.kind) {
        case NV_COMP_ANIM_KIND_KEYFRAME: ca = build_pivoted_rotate_keyframe(anim, all_kfs, layer); break;
        case NV_COMP_ANIM_KIND_TIMED: ca = build_pivoted_rotate_timed(anim, layer); break;
        case NV_COMP_ANIM_KIND_SPRING: ca = build_pivoted_rotate_spring(anim, layer); break;
        default: return nil;
      }
    } else {
      ca = build_pivoted_scale(anim, all_kfs, layer);
    }
    if (ca != nil) apply_common_timing(ca, anim, layer);
    return ca;
  }

  NSString *keyPath = key_path_for_property(anim.property);
  if (keyPath == nil) return nil;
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
    if (it != tracks.end() && it->generation == anim.generation) {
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
