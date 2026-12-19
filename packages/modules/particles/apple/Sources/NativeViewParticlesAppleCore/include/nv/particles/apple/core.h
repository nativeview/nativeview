#ifndef NV_PARTICLES_APPLE_CORE_H
#define NV_PARTICLES_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_WATCH
#import <QuartzCore/QuartzCore.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NvParticlesPlatformView;
#else
#import <UIKit/UIKit.h>
typedef UIView NvParticlesPlatformView;
#endif
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvAppleParticlesParams {
  uint32_t shape;
  uint32_t emitter_shape;
  uint32_t mode;
  bool reduced_motion;
  bool paused;
  bool clip_to_bounds;
  uint32_t burst_seq;
  uint32_t count;
  uint32_t reduced_max_count;
  float birth_rate;
  uint32_t lifetime_ms;
  float velocity;
  float spread_deg;
  float direction_deg;
  float gravity;
  float drag;
  float spin_speed;
  float scale;
  float origin_x;
  float origin_y;
  uint32_t palette_len;
  uint32_t palette[6];
  float base_opacity;
  bool visible;
} NvAppleParticlesParams;

#ifdef __cplusplus
}
#endif

#if defined(__OBJC__) && !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

/// Platform-native Apple `CAEmitterLayer` + `CAEmitterCell` particle view shared by macOS AppKit,
/// iOS/tvOS/visionOS UIKit, and SwiftUI (`NvParticlesOverlayComponent`).
///
/// Always passes pointer/touch hit-testing through to views underneath (`hitTest: => nil` on
/// macOS, `userInteractionEnabled = NO` / `pointInside:withEvent: => NO` on iOS).
#if TARGET_OS_OSX
@interface NvAppleParticlesView : NSView
#else
@interface NvAppleParticlesView : UIView
#endif
@property (nonatomic, readonly) CAEmitterLayer *nvEmitterLayer;
@property (nonatomic, readonly) uint32_t nvLastBurstSeq;
@property (nonatomic, readonly) NSUInteger nvActiveCellCount;
@property (nonatomic, readonly) BOOL nvUsingReducedMotion;
@property (nonatomic, readonly) float nvEffectiveBirthRate;

- (void)applyParticlesParams:(NvAppleParticlesParams)params;
- (void)stopEmission;
@end

NS_ASSUME_NONNULL_END
#endif

#endif /* NV_PARTICLES_APPLE_CORE_H */
