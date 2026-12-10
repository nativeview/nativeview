#import "nv/splash/apple/impl.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#include <nv/splash/validation.h>

#include <dispatch/dispatch.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdlib.h>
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
#error "impl.m requires ARC (-fobjc-arc)"
#endif

#ifdef NV_SPLASH_APPLE_RUST_BUILD
#define NvSplashMacOverlayView NvSplashRsMacOverlayView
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

#if defined(NV_SPLASH_HAS_APPKIT)
@interface NvSplashMacOverlayView : NSView
@property(nonatomic, copy) NSString *lightHex;
@property(nonatomic, copy) NSString *darkHex;
@property(nonatomic, copy) NSString *lightImageName;
@property(nonatomic, copy) NSString *darkImageName;
@property(nonatomic, weak) NSImageView *iconImageView;
- (void)applyEffectiveAppearance;
@end

@implementation NvSplashMacOverlayView
- (BOOL)isFlipped { return YES; }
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

struct NvSplashAppleHandle {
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
};

static void nv_splash_run_on_main_async(dispatch_block_t block) {
  if ([NSThread isMainThread]) block();
  else dispatch_async(dispatch_get_main_queue(), block);
}

static BOOL nv_splash_reduce_motion_enabled(NvSplashAppleHandle *h) {
  const int8_t ov = atomic_load_explicit(&h->reduce_motion_override, memory_order_acquire);
  if (ov >= 0) return ov != 0;
#if defined(NV_SPLASH_HAS_UIKIT)
  return UIAccessibilityIsReduceMotionEnabled();
#elif defined(NV_SPLASH_HAS_APPKIT)
  return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
#else
  return NO;
#endif
}

static NSString *nv_plist_string(NSDictionary *info, NSString *key) {
  id raw = info[key];
  return ([raw isKindOfClass:[NSString class]] && [(NSString *)raw length] > 0)
             ? [(NSString *)raw copy]
             : nil;
}

static void nv_splash_populate_from_info_plist(NvSplashAppleHandle *h, NSDictionary *info) {
  h->image_width_pt = nv_splash_default_image_width_dp();
  if (![info isKindOfClass:[NSDictionary class]]) {
    h->has_splash = NO;
    return;
  }
  h->background_hex = nv_plist_string(info, kPlistKeyBackground);
  h->dark_background_hex = nv_plist_string(info, kPlistKeyDarkBackground);
  h->image_name = nv_plist_string(info, kPlistKeyImage);
  h->dark_image_name = nv_plist_string(info, kPlistKeyDarkImage);

  id rawWidth = info[kPlistKeyImageWidth];
  long long w = 0;
  if ([rawWidth isKindOfClass:[NSNumber class]]) w = [(NSNumber *)rawWidth longLongValue];
  else if ([rawWidth isKindOfClass:[NSString class]]) w = [(NSString *)rawWidth longLongValue];
  if (w > 0 && w <= 0xFFFF) h->image_width_pt = nv_sanitize_width_pt((uint32_t)w);

  NSString *rawHold = nv_plist_string(info, kPlistKeyHold);
  if (rawHold != nil) {
    NSString *trimmed = [[rawHold
        stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]]
        lowercaseString];
    h->hold_manual = [trimmed isEqualToString:@"manual"];
  }
  h->has_splash = (h->background_hex != nil || h->dark_background_hex != nil ||
                   h->image_name != nil || h->dark_image_name != nil);
}

static NvSplashAppleHandle *nv_splash_alloc_handle(BOOL is_shared) {
  NvSplashAppleHandle *h = (NvSplashAppleHandle *)calloc(1u, sizeof(NvSplashAppleHandle));
  if (h == NULL) return NULL;
  pthread_mutex_init(&h->mu, NULL);
  h->is_shared = is_shared;
  atomic_init(&h->reduce_motion_override, -1);
  atomic_init(&h->destroyed, 0u);
  atomic_init(&h->state, NV_SPLASH_STATE_HIDDEN);
  h->image_width_pt = nv_splash_default_image_width_dp();
  return h;
}

static void nv_splash_refresh_metrics_main_locked(NvSplashAppleHandle *h) {
  NvSplashAppleMetrics m;
  memset(&m, 0, sizeof(m));
  m.visible = (atomic_load_explicit(&h->state, memory_order_acquire) != NV_SPLASH_STATE_HIDDEN) ? 1u : 0u;
#if defined(NV_SPLASH_HAS_UIKIT)
  UIWindow *win = h->window;
  if (win != nil) {
    const CGSize sz = win.bounds.size;
    if (isfinite(sz.width) && sz.width >= 0.0) m.viewport_width = (float)sz.width;
    if (isfinite(sz.height) && sz.height >= 0.0) m.viewport_height = (float)sz.height;
    if (h->overlay_view != nil && h->icon_view != nil && h->icon_view.superview != nil) {
      [h->overlay_view layoutIfNeeded];
      const CGRect r = [h->icon_view convertRect:h->icon_view.bounds toView:win];
      if (isfinite(r.origin.x) && isfinite(r.origin.y) && r.size.width > 0.0 && r.size.height > 0.0) {
        m.has_icon_rect = 1u;
        m.icon_x = (float)r.origin.x;
        m.icon_y = (float)r.origin.y;
        m.icon_width = (float)r.size.width;
        m.icon_height = (float)r.size.height;
      }
    }
  }
#elif defined(NV_SPLASH_HAS_APPKIT)
  NSView *content = h->window.contentView;
  if (content != nil) {
    const CGSize sz = content.bounds.size;
    if (isfinite(sz.width) && sz.width >= 0.0) m.viewport_width = (float)sz.width;
    if (isfinite(sz.height) && sz.height >= 0.0) m.viewport_height = (float)sz.height;
    if (h->overlay_view != nil && h->icon_view != nil && h->icon_view.superview != nil) {
      [h->overlay_view layoutSubtreeIfNeeded];
      const NSRect r = [h->icon_view convertRect:h->icon_view.bounds toView:content];
      if (isfinite(r.origin.x) && isfinite(r.origin.y) && r.size.width > 0.0 && r.size.height > 0.0) {
        const CGFloat topY = content.isFlipped ? r.origin.y : (sz.height - (r.origin.y + r.size.height));
        m.has_icon_rect = 1u;
        m.icon_x = (float)r.origin.x;
        m.icon_y = (float)topY;
        m.icon_width = (float)r.size.width;
        m.icon_height = (float)r.size.height;
      }
    }
  }
#endif
  h->cached_metrics = m;
}

static void nv_splash_remove_overlay_main(NvSplashAppleHandle *h) {
  pthread_mutex_lock(&h->mu);
#if defined(NV_SPLASH_HAS_UIKIT)
  UIView *overlay = h->overlay_view;
  h->overlay_view = nil;
  h->icon_view = nil;
#elif defined(NV_SPLASH_HAS_APPKIT)
  NSView *overlay = h->overlay_view;
  h->overlay_view = nil;
  h->icon_view = nil;
#endif
  atomic_store_explicit(&h->state, NV_SPLASH_STATE_HIDDEN, memory_order_release);
  nv_splash_refresh_metrics_main_locked(h);
  pthread_mutex_unlock(&h->mu);
#if defined(NV_SPLASH_HAS_UIKIT) || defined(NV_SPLASH_HAS_APPKIT)
  if (overlay != nil) [overlay removeFromSuperview];
#endif
}

static void nv_splash_schedule_headless_finish(NvSplashAppleHandle *h, uint32_t duration_ms) {
  dispatch_after(
      dispatch_time(DISPATCH_TIME_NOW, (int64_t)((uint64_t)duration_ms * NSEC_PER_MSEC)),
      dispatch_get_main_queue(), ^{
        if (atomic_load_explicit(&h->destroyed, memory_order_acquire) != 0u) return;
        nv_splash_remove_overlay_main(h);
      });
}

uint8_t nv_splash_apple_is_supported(void) {
#if defined(NV_SPLASH_HAS_UIKIT) || defined(NV_SPLASH_HAS_APPKIT)
  return 1u;
#else
  return 0u;
#endif
}

NvSplashAppleHandle *nv_splash_apple_shared(void) {
  static NvSplashAppleHandle *g_shared = NULL;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    @autoreleasepool {
      NvSplashAppleHandle *h = nv_splash_alloc_handle(YES);
      if (h != NULL) {
        nv_splash_populate_from_info_plist(h, NSBundle.mainBundle.infoDictionary);
        atomic_store_explicit(&h->state, h->has_splash ? NV_SPLASH_STATE_VISIBLE : NV_SPLASH_STATE_HIDDEN,
                              memory_order_release);
        h->cached_metrics.visible = h->has_splash ? 1u : 0u;
      }
      g_shared = h;
    }
  });
  return g_shared;
}

NvSplashAppleHandle *nv_splash_apple_create(void) {
  @autoreleasepool {
    NvSplashAppleHandle *h = nv_splash_alloc_handle(NO);
    if (h == NULL) return NULL;
    nv_splash_populate_from_info_plist(h, NSBundle.mainBundle.infoDictionary);
    atomic_store_explicit(&h->state, h->has_splash ? NV_SPLASH_STATE_VISIBLE : NV_SPLASH_STATE_HIDDEN,
                          memory_order_release);
    h->cached_metrics.visible = h->has_splash ? 1u : 0u;
    return h;
  }
}

NvSplashAppleHandle *nv_splash_apple_create_with_config(const NvSplashAppleConfig *config) {
  if (config == NULL) return NULL;
  @autoreleasepool {
    NvSplashAppleHandle *h = nv_splash_alloc_handle(NO);
    if (h == NULL) return NULL;
    h->background_hex = nv_copy_nsstring(config->background_hex);
    h->dark_background_hex = nv_copy_nsstring(config->dark_background_hex);
    h->image_name = nv_copy_nsstring(config->image_name);
    h->dark_image_name = nv_copy_nsstring(config->dark_image_name);
    h->image_width_pt = nv_sanitize_width_pt(config->image_width_pt);
    h->hold_manual = config->hold_manual != 0u;
    h->has_splash = config->has_splash != 0u;
    atomic_store_explicit(&h->state, h->has_splash ? NV_SPLASH_STATE_VISIBLE : NV_SPLASH_STATE_HIDDEN,
                          memory_order_release);
    h->cached_metrics.visible = h->has_splash ? 1u : 0u;
    return h;
  }
}

void nv_splash_apple_destroy(NvSplashAppleHandle *handle) {
  if (handle == NULL || handle->is_shared) return;
  @autoreleasepool {
    atomic_store_explicit(&handle->destroyed, 1u, memory_order_release);
    pthread_mutex_lock(&handle->mu);
#if defined(NV_SPLASH_HAS_UIKIT)
    UIView *overlay = handle->overlay_view;
    handle->overlay_view = nil; handle->icon_view = nil; handle->window = nil;
#elif defined(NV_SPLASH_HAS_APPKIT)
    NSView *overlay = handle->overlay_view;
    handle->overlay_view = nil; handle->icon_view = nil; handle->window = nil;
#endif
    handle->background_hex = nil; handle->dark_background_hex = nil;
    handle->image_name = nil; handle->dark_image_name = nil;
    pthread_mutex_unlock(&handle->mu);
#if defined(NV_SPLASH_HAS_UIKIT) || defined(NV_SPLASH_HAS_APPKIT)
    if (overlay != nil) nv_splash_run_on_main_async(^{ [overlay removeFromSuperview]; });
#endif
    pthread_mutex_destroy(&handle->mu);
    free(handle);
  }
}

void nv_splash_apple_attach_window_handle(NvSplashAppleHandle *handle, void *native_window) {
  if (handle == NULL || native_window == NULL) return;
  @autoreleasepool {
    if (atomic_load_explicit(&handle->destroyed, memory_order_acquire) != 0u ||
        atomic_load_explicit(&handle->state, memory_order_acquire) != NV_SPLASH_STATE_VISIBLE) return;
#if defined(NV_SPLASH_HAS_UIKIT)
    UIWindow *win = (__bridge UIWindow *)native_window;
    if (![win isKindOfClass:[UIWindow class]]) return;
    nv_splash_run_on_main_async(^{
      if (atomic_load_explicit(&handle->destroyed, memory_order_acquire) != 0u) return;
      pthread_mutex_lock(&handle->mu);
      if (!handle->has_splash ||
          atomic_load_explicit(&handle->state, memory_order_acquire) != NV_SPLASH_STATE_VISIBLE) {
        pthread_mutex_unlock(&handle->mu);
        return;
      }
      UIView *prev = handle->overlay_view;
      handle->window = win;
      UIView *overlay = [[UIView alloc] initWithFrame:win.bounds];
      overlay.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
      overlay.userInteractionEnabled = YES;
      UIColor *namedBg = [UIColor colorNamed:@"NvSplashBackground"];
      if (namedBg != nil) {
        overlay.backgroundColor = namedBg;
      } else {
        NSString *lightHex = handle->background_hex;
        NSString *darkHex = handle->dark_background_hex;
        overlay.backgroundColor = [UIColor colorWithDynamicProvider:^UIColor *(UITraitCollection *t) {
          CGFloat r = 1.0, g = 1.0, b = 1.0;
          NSString *chosen = (t.userInterfaceStyle == UIUserInterfaceStyleDark && darkHex.length > 0)
                                 ? darkHex : lightHex;
          return nv_parse_hex_rgb(chosen, &r, &g, &b)
                     ? [UIColor colorWithRed:r green:g blue:b alpha:1.0]
                     : UIColor.systemBackgroundColor;
        }];
      }
      UIImage *image = handle->image_name.length > 0 ? [UIImage imageNamed:handle->image_name] : nil;
      UIImageView *iconView = nil;
      if (image != nil) {
        iconView = [[UIImageView alloc] initWithImage:image];
        iconView.contentMode = UIViewContentModeScaleAspectFit;
        iconView.translatesAutoresizingMaskIntoConstraints = NO;
        [overlay addSubview:iconView];
        const CGFloat w = (CGFloat)handle->image_width_pt;
        const CGFloat h = w * ((image.size.width > 0.0 && image.size.height > 0.0)
                                   ? (image.size.height / image.size.width) : 1.0);
        [NSLayoutConstraint activateConstraints:@[
          [iconView.centerXAnchor constraintEqualToAnchor:overlay.centerXAnchor],
          [iconView.centerYAnchor constraintEqualToAnchor:overlay.centerYAnchor],
          [iconView.widthAnchor constraintEqualToConstant:w],
          [iconView.heightAnchor constraintEqualToConstant:h],
        ]];
      }
      if (prev != nil) [prev removeFromSuperview];
      [win addSubview:overlay];
      [win bringSubviewToFront:overlay];
      [overlay layoutIfNeeded];
      handle->overlay_view = overlay;
      handle->icon_view = iconView;
      nv_splash_refresh_metrics_main_locked(handle);
      pthread_mutex_unlock(&handle->mu);
    });
#elif defined(NV_SPLASH_HAS_APPKIT)
    NSWindow *win = (__bridge NSWindow *)native_window;
    if (![win isKindOfClass:[NSWindow class]]) return;
    nv_splash_run_on_main_async(^{
      if (atomic_load_explicit(&handle->destroyed, memory_order_acquire) != 0u) return;
      NSView *content = win.contentView;
      if (content == nil) return;
      pthread_mutex_lock(&handle->mu);
      if (!handle->has_splash ||
          atomic_load_explicit(&handle->state, memory_order_acquire) != NV_SPLASH_STATE_VISIBLE) {
        pthread_mutex_unlock(&handle->mu);
        return;
      }
      NSView *prev = handle->overlay_view;
      handle->window = win;
      NvSplashMacOverlayView *overlay = [[NvSplashMacOverlayView alloc] initWithFrame:content.bounds];
      overlay.wantsLayer = YES;
      overlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
      overlay.lightHex = handle->background_hex;
      overlay.darkHex = handle->dark_background_hex;
      overlay.lightImageName = handle->image_name;
      overlay.darkImageName = handle->dark_image_name;
      NSImage *image = nil;
      if (handle->image_name.length > 0)
        image = [NSBundle.mainBundle imageForResource:handle->image_name] ?: [NSImage imageNamed:handle->image_name];
      if (image == nil && handle->dark_image_name.length > 0)
        image = [NSBundle.mainBundle imageForResource:handle->dark_image_name] ?: [NSImage imageNamed:handle->dark_image_name];
      NSImageView *iconView = nil;
      if (image != nil) {
        iconView = [[NSImageView alloc] initWithFrame:NSZeroRect];
        iconView.image = image;
        iconView.imageScaling = NSImageScaleProportionallyUpOrDown;
        iconView.translatesAutoresizingMaskIntoConstraints = NO;
        [overlay addSubview:iconView];
        const CGFloat w = (CGFloat)handle->image_width_pt;
        const CGFloat h = w * ((image.size.width > 0.0 && image.size.height > 0.0)
                                   ? (image.size.height / image.size.width) : 1.0);
        [NSLayoutConstraint activateConstraints:@[
          [iconView.centerXAnchor constraintEqualToAnchor:overlay.centerXAnchor],
          [iconView.centerYAnchor constraintEqualToAnchor:overlay.centerYAnchor],
          [iconView.widthAnchor constraintEqualToConstant:w],
          [iconView.heightAnchor constraintEqualToConstant:h],
        ]];
        overlay.iconImageView = iconView;
      }
      if (prev != nil) [prev removeFromSuperview];
      [content addSubview:overlay positioned:NSWindowAbove relativeTo:nil];
      [overlay applyEffectiveAppearance];
      [overlay layoutSubtreeIfNeeded];
      handle->overlay_view = overlay;
      handle->icon_view = iconView;
      nv_splash_refresh_metrics_main_locked(handle);
      pthread_mutex_unlock(&handle->mu);
    });
#else
    (void)native_window;
#endif
  }
}

void nv_splash_apple_attach_window(void *native_window) {
  nv_splash_apple_attach_window_handle(nv_splash_apple_shared(), native_window);
}

void nv_splash_apple_notify_first_frame_handle(NvSplashAppleHandle *handle) {
  if (handle == NULL) return;
  @autoreleasepool {
    pthread_mutex_lock(&handle->mu);
    const BOOL shouldHide =
        atomic_load_explicit(&handle->state, memory_order_acquire) == NV_SPLASH_STATE_VISIBLE &&
        !handle->hold_manual && !handle->auto_hide_prevented;
    pthread_mutex_unlock(&handle->mu);
    if (shouldHide) (void)nv_splash_apple_hide(handle, NV_SPLASH_EXIT_INSTANT, 0u, 0u);
  }
}

void nv_splash_apple_notify_first_frame(void) {
  nv_splash_apple_notify_first_frame_handle(nv_splash_apple_shared());
}

int32_t nv_splash_apple_prevent_auto_hide(NvSplashAppleHandle *handle) {
  if (handle == NULL) return NV_SPLASH_APPLE_INVALID_ARG;
  pthread_mutex_lock(&handle->mu);
  handle->auto_hide_prevented = YES;
  pthread_mutex_unlock(&handle->mu);
  return NV_SPLASH_APPLE_OK;
}

int32_t nv_splash_apple_hide(
    NvSplashAppleHandle *handle, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  if (handle == NULL || !nv_splash_is_valid_exit(kind, duration_ms, scale_x1000)) {
    return NV_SPLASH_APPLE_INVALID_ARG;
  }
  @autoreleasepool {
    pthread_mutex_lock(&handle->mu);
    const uint8_t cur = atomic_load_explicit(&handle->state, memory_order_acquire);
    if (cur == NV_SPLASH_STATE_HIDING || cur == NV_SPLASH_STATE_HIDDEN) {
      pthread_mutex_unlock(&handle->mu);
      return NV_SPLASH_APPLE_OK;
    }
    const BOOL reduceMotion = nv_splash_reduce_motion_enabled(handle);
    if (kind == NV_SPLASH_EXIT_INSTANT || duration_ms == 0u) {
      atomic_store_explicit(&handle->state, NV_SPLASH_STATE_HIDDEN, memory_order_release);
      handle->cached_metrics.visible = 0u;
      pthread_mutex_unlock(&handle->mu);
      nv_splash_run_on_main_async(^{
        if (atomic_load_explicit(&handle->destroyed, memory_order_acquire) == 0u)
          nv_splash_remove_overlay_main(handle);
      });
      return NV_SPLASH_APPLE_OK;
    }
    atomic_store_explicit(&handle->state, NV_SPLASH_STATE_HIDING, memory_order_release);
    handle->cached_metrics.visible = 1u;
    pthread_mutex_unlock(&handle->mu);

    const NSTimeInterval durationSec = ((NSTimeInterval)duration_ms) / 1000.0;
    const CGFloat targetScale = ((CGFloat)scale_x1000) / 1000.0;
    nv_splash_run_on_main_async(^{
      if (atomic_load_explicit(&handle->destroyed, memory_order_acquire) != 0u) return;
#if defined(NV_SPLASH_HAS_UIKIT)
      pthread_mutex_lock(&handle->mu);
      UIView *overlay = handle->overlay_view;
      pthread_mutex_unlock(&handle->mu);
      if (overlay == nil) { nv_splash_schedule_headless_finish(handle, duration_ms); return; }
      overlay.userInteractionEnabled = NO;
      [UIView animateWithDuration:durationSec delay:0.0 options:UIViewAnimationOptionCurveEaseOut
          animations:^{
            overlay.alpha = 0.0;
            if (kind == NV_SPLASH_EXIT_SCALE_FADE && !reduceMotion)
              overlay.transform = CGAffineTransformMakeScale(targetScale, targetScale);
          }
          completion:^(__unused BOOL finished) {
            if (atomic_load_explicit(&handle->destroyed, memory_order_acquire) == 0u)
              nv_splash_remove_overlay_main(handle);
          }];
#elif defined(NV_SPLASH_HAS_APPKIT)
      pthread_mutex_lock(&handle->mu);
      NvSplashMacOverlayView *overlay = handle->overlay_view;
      pthread_mutex_unlock(&handle->mu);
      if (overlay == nil) { nv_splash_schedule_headless_finish(handle, duration_ms); return; }
      if (kind == NV_SPLASH_EXIT_SCALE_FADE && !reduceMotion && overlay.layer != nil) {
        CALayer *layer = overlay.layer;
        const CGRect b = layer.bounds;
        layer.anchorPoint = CGPointMake(0.5, 0.5);
        layer.position = CGPointMake(CGRectGetMidX(b), CGRectGetMidY(b));
        CABasicAnimation *scaleAnim = [CABasicAnimation animationWithKeyPath:@"transform.scale"];
        scaleAnim.fromValue = @1.0;
        scaleAnim.toValue = @(targetScale);
        scaleAnim.duration = durationSec;
        scaleAnim.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseOut];
        scaleAnim.fillMode = kCAFillModeForwards;
        scaleAnim.removedOnCompletion = NO;
        [layer addAnimation:scaleAnim forKey:@"nvSplashScale"];
      }
      [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = durationSec;
        ctx.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseOut];
        overlay.animator.alphaValue = 0.0;
      } completionHandler:^{
        if (atomic_load_explicit(&handle->destroyed, memory_order_acquire) == 0u)
          nv_splash_remove_overlay_main(handle);
      }];
#else
      nv_splash_remove_overlay_main(handle);
#endif
    });
    return NV_SPLASH_APPLE_OK;
  }
}

int32_t nv_splash_apple_state(NvSplashAppleHandle *handle, uint8_t *out_state) {
  if (handle == NULL || out_state == NULL) return NV_SPLASH_APPLE_INVALID_ARG;
  *out_state = atomic_load_explicit(&handle->state, memory_order_acquire);
  return NV_SPLASH_APPLE_OK;
}

int32_t nv_splash_apple_metrics(NvSplashAppleHandle *handle, NvSplashAppleMetrics *out_metrics) {
  if (handle == NULL || out_metrics == NULL) return NV_SPLASH_APPLE_INVALID_ARG;
  @autoreleasepool {
    pthread_mutex_lock(&handle->mu);
    if ([NSThread isMainThread]) nv_splash_refresh_metrics_main_locked(handle);
    else handle->cached_metrics.visible =
        (atomic_load_explicit(&handle->state, memory_order_acquire) != NV_SPLASH_STATE_HIDDEN) ? 1u : 0u;
    *out_metrics = handle->cached_metrics;
    pthread_mutex_unlock(&handle->mu);
    if (!nv_splash_is_valid_metrics(out_metrics->icon_x, out_metrics->icon_y, out_metrics->icon_width,
                                    out_metrics->icon_height, out_metrics->viewport_width,
                                    out_metrics->viewport_height)) {
      memset(out_metrics, 0, sizeof(*out_metrics));
      return NV_SPLASH_APPLE_INVALID_ARG;
    }
    return NV_SPLASH_APPLE_OK;
  }
}

void nv_splash_apple_set_reduce_motion_override(NvSplashAppleHandle *handle, int8_t override_value) {
  if (handle == NULL) return;
  atomic_store_explicit(&handle->reduce_motion_override, override_value, memory_order_release);
}
