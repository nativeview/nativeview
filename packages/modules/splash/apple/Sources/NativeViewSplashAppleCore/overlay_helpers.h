/* Internal Apple splash helpers (Info.plist parsing, hex RGB parsing, ARC state object, and
 * macOS AppKit container/overlay views). Included only by `impl.m`. */
#ifndef NV_SPLASH_APPLE_OVERLAY_HELPERS_H
#define NV_SPLASH_APPLE_OVERLAY_HELPERS_H

#import "nv/splash/apple/impl.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#include <nv/splash/validation.h>

#include <dispatch/dispatch.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <string.h>

#if TARGET_OS_IPHONE && !TARGET_OS_WATCH
#import <QuartzCore/QuartzCore.h>
#import <UIKit/UIKit.h>
#define NV_SPLASH_HAS_UIKIT 1
#elif TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#define NV_SPLASH_HAS_APPKIT 1
#endif

#if !__has_feature(objc_arc)
#error "Apple splash core requires ARC (-fobjc-arc)"
#endif

#ifdef NV_SPLASH_APPLE_RUST_BUILD
#define NvSplashAppleState NvSplashRsAppleState
#define NvSplashMacOverlayView NvSplashRsMacOverlayView
#define NvSplashMacContainerView NvSplashRsMacContainerView
#endif

static NSString *const kPlistKeyBackground = @"NvSplashBackground";
static NSString *const kPlistKeyDarkBackground = @"NvSplashDarkBackground";
static NSString *const kPlistKeyImage = @"NvSplashImage";
static NSString *const kPlistKeyDarkImage = @"NvSplashDarkImage";
static NSString *const kPlistKeyImageWidth = @"NvSplashImageWidth";
static NSString *const kPlistKeyHold = @"NvSplashHold";

static BOOL nv_parse_hex_rgb(NSString *hex, CGFloat *r, CGFloat *g, CGFloat *b) {
  if (hex == nil) return NO;
  NSString *trimmed =
      [hex stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
  if ([trimmed hasPrefix:@"#"]) trimmed = [trimmed substringFromIndex:1];
  if (trimmed.length != 6) return NO;
  unsigned int rgb = 0u;
  NSScanner *scanner = [NSScanner scannerWithString:trimmed];
  if (![scanner scanHexInt:&rgb] || !scanner.isAtEnd) return NO;
  *r = ((rgb >> 16) & 0xFFu) / 255.0;
  *g = ((rgb >> 8) & 0xFFu) / 255.0;
  *b = (rgb & 0xFFu) / 255.0;
  return YES;
}

static uint32_t nv_sanitize_width_pt(uint32_t raw) {
  return (raw != 0u && nv_splash_is_valid_image_width_dp(raw)) ? raw
                                                               : nv_splash_default_image_width_dp();
}

static NSString *nv_copy_nsstring(const char *utf8) {
  return (utf8 != NULL && utf8[0] != '\0') ? [NSString stringWithUTF8String:utf8] : nil;
}

static NSString *nv_plist_string(NSDictionary *info, NSString *key) {
  id raw = info[key];
  return ([raw isKindOfClass:[NSString class]] && [(NSString *)raw length] > 0)
             ? [(NSString *)raw copy]
             : nil;
}

#if defined(NV_SPLASH_HAS_APPKIT)
@interface NvSplashMacContainerView : NSView
@end
@implementation NvSplashMacContainerView
@end

@interface NvSplashMacOverlayView : NSView
@property(nonatomic, copy) NSString *lightHex;
@property(nonatomic, copy) NSString *darkHex;
@property(nonatomic, copy) NSString *lightImageName;
@property(nonatomic, copy) NSString *darkImageName;
@property(nonatomic, weak) NSImageView *iconImageView;
@property(atomic) BOOL passThroughInput;
- (void)applyEffectiveAppearance;
@end

@implementation NvSplashMacOverlayView
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point {
  if (self.passThroughInput) return nil;
  return [super hitTest:point];
}
- (void)viewDidChangeEffectiveAppearance {
  [super viewDidChangeEffectiveAppearance];
  [self applyEffectiveAppearance];
}
- (void)applyEffectiveAppearance {
  NSAppearanceName match = [self.effectiveAppearance
      bestMatchFromAppearancesWithNames:@[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]];
  const BOOL isDark = [match isEqualToString:NSAppearanceNameDarkAqua];
  CGFloat r = 1.0, g = 1.0, b = 1.0;
  NSString *hex = (isDark && self.darkHex.length > 0) ? self.darkHex : self.lightHex;
  self.layer.backgroundColor = nv_parse_hex_rgb(hex, &r, &g, &b)
      ? [NSColor colorWithSRGBRed:r green:g blue:b alpha:1.0].CGColor
      : NSColor.windowBackgroundColor.CGColor;
  NSImageView *imgView = self.iconImageView;
  if (imgView != nil) {
    NSString *name =
        (isDark && self.darkImageName.length > 0) ? self.darkImageName : self.lightImageName;
    if (name.length > 0) {
      NSImage *img = [NSBundle.mainBundle imageForResource:name] ?: [NSImage imageNamed:name];
      if (img != nil) imgView.image = img;
    }
  }
}
@end
#endif

/* ARC-owned state object bridged to `NvSplashAppleHandle *`. Dispatched main-queue and animation
 * completion blocks strongly retain this object, eliminating UAF on `nv_splash_apple_destroy`. */
@interface NvSplashAppleState : NSObject {
 @public
  pthread_mutex_t mu;
  _Atomic uint8_t state;
  _Atomic int8_t reduce_motion_override;
  _Atomic uint8_t destroyed;
  BOOL is_shared, has_splash, hold_manual, auto_hide_prevented;
  uint32_t image_width_pt;
  NSString *background_hex, *dark_background_hex, *image_name, *dark_image_name;
  NvSplashAppleMetrics cached_metrics;
#if defined(NV_SPLASH_HAS_UIKIT)
  __weak UIWindow *window;
  UIView *overlay_view;
  __weak UIImageView *icon_view;
#elif defined(NV_SPLASH_HAS_APPKIT)
  __weak NSWindow *window;
  NvSplashMacOverlayView *overlay_view;
  __weak NSImageView *icon_view;
#endif
}
- (instancetype)initShared:(BOOL)shared;
@end

@implementation NvSplashAppleState
- (instancetype)initShared:(BOOL)shared {
  if ((self = [super init])) {
    pthread_mutex_init(&mu, NULL);
    is_shared = shared;
    atomic_init(&reduce_motion_override, -1);
    atomic_init(&destroyed, 0u);
    atomic_init(&state, NV_SPLASH_STATE_HIDDEN);
    image_width_pt = nv_splash_default_image_width_dp();
    memset(&cached_metrics, 0, sizeof(cached_metrics));
  }
  return self;
}
- (void)dealloc {
  pthread_mutex_destroy(&mu);
}
@end

static inline NvSplashAppleState *nv_state_from_handle(NvSplashAppleHandle *handle) {
  return handle != NULL ? (__bridge NvSplashAppleState *)handle : nil;
}

static void nv_splash_run_on_main_async(dispatch_block_t block) {
  if ([NSThread isMainThread]) block();
  else dispatch_async(dispatch_get_main_queue(), block);
}

/* Must be called ONLY on the main thread when checking live OS accessibility settings. */
static BOOL nv_splash_reduce_motion_on_main(NvSplashAppleState *s) {
  const int8_t ov = atomic_load_explicit(&s->reduce_motion_override, memory_order_acquire);
  if (ov >= 0) return ov != 0;
#if defined(NV_SPLASH_HAS_UIKIT)
  return UIAccessibilityIsReduceMotionEnabled();
#elif defined(NV_SPLASH_HAS_APPKIT)
  return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
#else
  return NO;
#endif
}

static void nv_splash_populate_from_info_plist(NvSplashAppleState *s, NSDictionary *info) {
  s->image_width_pt = nv_splash_default_image_width_dp();
  if (![info isKindOfClass:[NSDictionary class]]) {
    s->has_splash = NO;
    return;
  }
  s->background_hex = nv_plist_string(info, kPlistKeyBackground);
  s->dark_background_hex = nv_plist_string(info, kPlistKeyDarkBackground);
  s->image_name = nv_plist_string(info, kPlistKeyImage);
  s->dark_image_name = nv_plist_string(info, kPlistKeyDarkImage);

  id rawWidth = info[kPlistKeyImageWidth];
  long long w = 0;
  if ([rawWidth isKindOfClass:[NSNumber class]]) w = [(NSNumber *)rawWidth longLongValue];
  else if ([rawWidth isKindOfClass:[NSString class]]) w = [(NSString *)rawWidth longLongValue];
  if (w > 0 && w <= 0xFFFF) s->image_width_pt = nv_sanitize_width_pt((uint32_t)w);

  NSString *rawHold = nv_plist_string(info, kPlistKeyHold);
  if (rawHold != nil) {
    NSString *trimmed = [[rawHold
        stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]]
        lowercaseString];
    s->hold_manual = [trimmed isEqualToString:@"manual"];
  }
  s->has_splash = (s->background_hex != nil || s->dark_background_hex != nil ||
                   s->image_name != nil || s->dark_image_name != nil);
}

#endif /* NV_SPLASH_APPLE_OVERLAY_HELPERS_H */
