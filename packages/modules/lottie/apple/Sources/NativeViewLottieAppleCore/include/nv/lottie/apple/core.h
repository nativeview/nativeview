#ifndef NV_LOTTIE_APPLE_CORE_H
#define NV_LOTTIE_APPLE_CORE_H

#include <TargetConditionals.h>
#include <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_WATCH
#import <QuartzCore/QuartzCore.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#else
#import <UIKit/UIKit.h>
#endif
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvAppleLottieParams {
  bool playing;
  uint32_t loop_mode;
  uint32_t fit;
  uint32_t flags;
  float speed;
  float progress;
  float start_frame;
  float end_frame;
  float reduced_motion_frame;
  uint32_t play_seq;
  float base_opacity;
  bool visible;
  bool has_primary_color;
  uint32_t primary_color;
  bool mirror_x;
} NvAppleLottieParams;

/// Stateless CoreGraphics renderer drawing one evaluated frame of a validated `NVLT` v2
/// flat word blob into `ctx` inside `bounds` (top-left Y-down coordinate space).
bool nv_apple_cg_lottie_render_frame(CGContextRef _Nullable ctx,
                                     CGRect bounds,
                                     const uint8_t *_Nullable bytes,
                                     size_t byte_len,
                                     const uint8_t *_Nullable slots_bytes,
                                     size_t slots_byte_len,
                                     float frame,
                                     uint32_t fit_mode,
                                     bool has_primary_color,
                                     uint32_t primary_color,
                                     bool mirror_x);

/// Resolves the static frame metadata of a validated `NVLT` v2 asset blob.
bool nv_apple_lottie_header_info(const uint8_t *_Nullable bytes,
                                 size_t byte_len,
                                 float *_Nullable out_width,
                                 float *_Nullable out_height,
                                 float *_Nullable out_fps,
                                 float *_Nullable out_in_frame,
                                 float *_Nullable out_out_frame);

#ifdef __cplusplus
}
#endif

#if defined(__OBJC__) && !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

#if TARGET_OS_OSX
@interface NvAppleLottieView : NSView
#else
@interface NvAppleLottieView : UIView
#endif
@property (nonatomic, readonly) float nvCurrentFrame;
@property (nonatomic, readonly) BOOL nvDisplayLinkActive;
@property (nonatomic, readonly) BOOL nvUsingReducedMotion;
@property (nonatomic, copy, nullable) void (^nvOnComplete)(void);

- (void)applyLottieParams:(NvAppleLottieParams)params
                assetData:(nullable NSData *)assetData
                slotsData:(nullable NSData *)slotsData;
- (void)stepForTestingDeltaSeconds:(float)dtSeconds;
- (void)stopDisplayLink;
@end

NS_ASSUME_NONNULL_END
#endif

#endif /* NV_LOTTIE_APPLE_CORE_H */
