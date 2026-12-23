#import "overlay_helpers.h"

static void nv_splash_refresh_metrics_main_locked(NvSplashAppleState *s) {
  NvSplashAppleMetrics m;
  memset(&m, 0, sizeof(m));
  m.visible = (atomic_load_explicit(&s->state, memory_order_acquire) != NV_SPLASH_STATE_HIDDEN) ? 1u : 0u;
#if defined(NV_SPLASH_HAS_UIKIT)
  UIWindow *win = s->window;
  if (win != nil) {
    const CGSize sz = win.bounds.size;
    if (isfinite(sz.width) && sz.width >= 0.0) m.viewport_width = (float)sz.width;
    if (isfinite(sz.height) && sz.height >= 0.0) m.viewport_height = (float)sz.height;
    if (s->overlay_view != nil && s->icon_view != nil && s->icon_view.superview != nil) {
      [s->overlay_view layoutIfNeeded];
      const CGRect r = [s->icon_view convertRect:s->icon_view.bounds toView:win];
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
  NSView *content = s->window.contentView;
  if (content != nil) {
    const CGSize sz = content.bounds.size;
    if (isfinite(sz.width) && sz.width >= 0.0) m.viewport_width = (float)sz.width;
    if (isfinite(sz.height) && sz.height >= 0.0) m.viewport_height = (float)sz.height;
    if (s->overlay_view != nil && s->icon_view != nil && s->icon_view.superview != nil) {
      [s->overlay_view layoutSubtreeIfNeeded];
      const NSRect r = [s->icon_view convertRect:s->icon_view.bounds toView:content];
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
  s->cached_metrics = m;
}

static void nv_splash_remove_overlay_main(NvSplashAppleState *s) {
  pthread_mutex_lock(&s->mu);
#if defined(NV_SPLASH_HAS_UIKIT)
  UIView *overlay = s->overlay_view;
  s->overlay_view = nil;
  s->icon_view = nil;
#elif defined(NV_SPLASH_HAS_APPKIT)
  NSView *overlay = s->overlay_view;
  s->overlay_view = nil;
  s->icon_view = nil;
#endif
  atomic_store_explicit(&s->state, NV_SPLASH_STATE_HIDDEN, memory_order_release);
  nv_splash_refresh_metrics_main_locked(s);
  pthread_mutex_unlock(&s->mu);
#if defined(NV_SPLASH_HAS_UIKIT) || defined(NV_SPLASH_HAS_APPKIT)
  if (overlay != nil) [overlay removeFromSuperview];
#endif
}

static void nv_splash_schedule_finish(NvSplashAppleState *s, uint32_t delay_ms) {
  dispatch_after(
      dispatch_time(DISPATCH_TIME_NOW, (int64_t)((uint64_t)delay_ms * NSEC_PER_MSEC)),
      dispatch_get_main_queue(), ^{
        if (atomic_load_explicit(&s->destroyed, memory_order_acquire) != 0u) return;
        if (atomic_load_explicit(&s->state, memory_order_acquire) == NV_SPLASH_STATE_HIDING) {
          nv_splash_remove_overlay_main(s);
        }
      });
}

uint8_t nv_splash_apple_is_supported(void) {
#if defined(NV_SPLASH_HAS_UIKIT) || defined(NV_SPLASH_HAS_APPKIT)
  return 1u;
#else
  return 0u;
#endif
}

uint32_t nv_splash_apple_default_image_width_pt(void) {
  return nv_splash_default_image_width_dp();
}

uint32_t nv_splash_apple_default_exit_duration_ms(void) {
  return nv_splash_default_exit_duration_ms();
}

NvSplashAppleHandle *nv_splash_apple_shared(void) {
  static NvSplashAppleState *g_shared = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    @autoreleasepool {
      NvSplashAppleState *s = [[NvSplashAppleState alloc] initShared:YES];
      nv_splash_populate_from_info_plist(s, NSBundle.mainBundle.infoDictionary);
      atomic_store_explicit(&s->state, s->has_splash ? NV_SPLASH_STATE_VISIBLE : NV_SPLASH_STATE_HIDDEN,
                            memory_order_release);
      s->cached_metrics.visible = s->has_splash ? 1u : 0u;
      g_shared = s;
    }
  });
  return (__bridge NvSplashAppleHandle *)g_shared;
}

NvSplashAppleHandle *nv_splash_apple_create(void) {
  @autoreleasepool {
    NvSplashAppleState *s = [[NvSplashAppleState alloc] initShared:NO];
    if (s == nil) return NULL;
    nv_splash_populate_from_info_plist(s, NSBundle.mainBundle.infoDictionary);
    atomic_store_explicit(&s->state, s->has_splash ? NV_SPLASH_STATE_VISIBLE : NV_SPLASH_STATE_HIDDEN,
                          memory_order_release);
    s->cached_metrics.visible = s->has_splash ? 1u : 0u;
    return (NvSplashAppleHandle *)CFBridgingRetain(s);
  }
}

NvSplashAppleHandle *nv_splash_apple_create_with_config(const NvSplashAppleConfig *config) {
  if (config == NULL) return NULL;
  @autoreleasepool {
    NvSplashAppleState *s = [[NvSplashAppleState alloc] initShared:NO];
    if (s == nil) return NULL;
    s->background_hex = nv_copy_nsstring(config->background_hex);
    s->dark_background_hex = nv_copy_nsstring(config->dark_background_hex);
    s->image_name = nv_copy_nsstring(config->image_name);
    s->dark_image_name = nv_copy_nsstring(config->dark_image_name);
    s->image_width_pt = nv_sanitize_width_pt(config->image_width_pt);
    s->hold_manual = config->hold_manual != 0u;
    s->has_splash = config->has_splash != 0u;
    atomic_store_explicit(&s->state, s->has_splash ? NV_SPLASH_STATE_VISIBLE : NV_SPLASH_STATE_HIDDEN,
                          memory_order_release);
    s->cached_metrics.visible = s->has_splash ? 1u : 0u;
    return (NvSplashAppleHandle *)CFBridgingRetain(s);
  }
}

void nv_splash_apple_destroy(NvSplashAppleHandle *handle) {
  if (handle == NULL) return;
  @autoreleasepool {
    NvSplashAppleState *s = nv_state_from_handle(handle);
    if (s == nil || s->is_shared) return;
    atomic_store_explicit(&s->destroyed, 1u, memory_order_release);
    pthread_mutex_lock(&s->mu);
#if defined(NV_SPLASH_HAS_UIKIT)
    UIView *overlay = s->overlay_view;
    s->overlay_view = nil; s->icon_view = nil; s->window = nil;
#elif defined(NV_SPLASH_HAS_APPKIT)
    NSView *overlay = s->overlay_view;
    s->overlay_view = nil; s->icon_view = nil; s->window = nil;
#endif
    pthread_mutex_unlock(&s->mu);
#if defined(NV_SPLASH_HAS_UIKIT) || defined(NV_SPLASH_HAS_APPKIT)
    if (overlay != nil) nv_splash_run_on_main_async(^{ [overlay removeFromSuperview]; });
#endif
    /* Drop caller ownership; any queued main-queue/animation block keeps `s` alive via ARC. */
    CFBridgingRelease(handle);
  }
}

void nv_splash_apple_attach_window_handle(NvSplashAppleHandle *handle, void *native_window) {
  NvSplashAppleState *s = nv_state_from_handle(handle);
  if (s == nil || native_window == NULL) return;
  @autoreleasepool {
    if (atomic_load_explicit(&s->destroyed, memory_order_acquire) != 0u ||
        atomic_load_explicit(&s->state, memory_order_acquire) != NV_SPLASH_STATE_VISIBLE) return;
#if defined(NV_SPLASH_HAS_UIKIT)
    UIWindow *win = (__bridge UIWindow *)native_window;
    if (![win isKindOfClass:[UIWindow class]]) return;
    nv_splash_run_on_main_async(^{
      if (atomic_load_explicit(&s->destroyed, memory_order_acquire) != 0u) return;
      pthread_mutex_lock(&s->mu);
      if (!s->has_splash ||
          atomic_load_explicit(&s->state, memory_order_acquire) != NV_SPLASH_STATE_VISIBLE) {
        pthread_mutex_unlock(&s->mu);
        return;
      }
      UIView *prev = s->overlay_view;
      s->window = win;
      UIView *overlay = [[UIView alloc] initWithFrame:win.bounds];
      overlay.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
      overlay.userInteractionEnabled = YES;
      UIColor *namedBg = [UIColor colorNamed:@"NvSplashBackground"];
      if (namedBg != nil) {
        overlay.backgroundColor = namedBg;
      } else {
        NSString *lightHex = s->background_hex;
        NSString *darkHex = s->dark_background_hex;
        overlay.backgroundColor = [UIColor colorWithDynamicProvider:^UIColor *(UITraitCollection *t) {
          CGFloat r = 1.0, g = 1.0, b = 1.0;
          NSString *chosen = (t.userInterfaceStyle == UIUserInterfaceStyleDark && darkHex.length > 0)
                                 ? darkHex : lightHex;
          if (nv_parse_hex_rgb(chosen, &r, &g, &b)) {
            return [UIColor colorWithRed:r green:g blue:b alpha:1.0];
          }
#if TARGET_OS_TV
          return (t.userInterfaceStyle == UIUserInterfaceStyleDark)
                     ? UIColor.blackColor
                     : UIColor.whiteColor;
#else
          return UIColor.systemBackgroundColor;
#endif
        }];
      }
      UIImage *image = s->image_name.length > 0 ? [UIImage imageNamed:s->image_name] : nil;
      UIImageView *iconView = nil;
      if (image != nil) {
        iconView = [[UIImageView alloc] initWithImage:image];
        iconView.contentMode = UIViewContentModeScaleAspectFit;
        iconView.translatesAutoresizingMaskIntoConstraints = NO;
        [overlay addSubview:iconView];
        const CGFloat w = (CGFloat)s->image_width_pt;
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
      s->overlay_view = overlay;
      s->icon_view = iconView;
      nv_splash_refresh_metrics_main_locked(s);
      pthread_mutex_unlock(&s->mu);
    });
#elif defined(NV_SPLASH_HAS_APPKIT)
    NSWindow *win = (__bridge NSWindow *)native_window;
    if (![win isKindOfClass:[NSWindow class]]) return;
    nv_splash_run_on_main_async(^{
      if (atomic_load_explicit(&s->destroyed, memory_order_acquire) != 0u) return;
      NSView *content = win.contentView;
      if (content == nil) return;
      pthread_mutex_lock(&s->mu);
      if (!s->has_splash ||
          atomic_load_explicit(&s->state, memory_order_acquire) != NV_SPLASH_STATE_VISIBLE) {
        pthread_mutex_unlock(&s->mu);
        return;
      }
      NSView *prev = s->overlay_view;
      s->window = win;

      /* Wrap existing contentView (e.g. NvAppKitSurfaceView) inside a container so the splash
       * overlay is a top-most sibling and later app subviews can never invert Z-order. */
      NSView *hostContainer = content;
      if (![content isKindOfClass:[NvSplashMacContainerView class]]) {
        const NSRect bounds = content.bounds;
        NvSplashMacContainerView *container = [[NvSplashMacContainerView alloc] initWithFrame:bounds];
        container.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        win.contentView = container;
        content.frame = container.bounds;
        content.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        [container addSubview:content];
        hostContainer = container;
      }

      NvSplashMacOverlayView *overlay =
          [[NvSplashMacOverlayView alloc] initWithFrame:hostContainer.bounds];
      overlay.wantsLayer = YES;
      overlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
      overlay.passThroughInput = NO;
      overlay.lightHex = s->background_hex;
      overlay.darkHex = s->dark_background_hex;
      overlay.lightImageName = s->image_name;
      overlay.darkImageName = s->dark_image_name;
      NSImage *image = nil;
      if (s->image_name.length > 0)
        image = [NSBundle.mainBundle imageForResource:s->image_name] ?: [NSImage imageNamed:s->image_name];
      if (image == nil && s->dark_image_name.length > 0)
        image = [NSBundle.mainBundle imageForResource:s->dark_image_name] ?: [NSImage imageNamed:s->dark_image_name];
      NSImageView *iconView = nil;
      if (image != nil) {
        iconView = [[NSImageView alloc] initWithFrame:NSZeroRect];
        iconView.image = image;
        iconView.imageScaling = NSImageScaleProportionallyUpOrDown;
        iconView.translatesAutoresizingMaskIntoConstraints = NO;
        [overlay addSubview:iconView];
        const CGFloat w = (CGFloat)s->image_width_pt;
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
      [hostContainer addSubview:overlay positioned:NSWindowAbove relativeTo:nil];
      [overlay applyEffectiveAppearance];
      [overlay layoutSubtreeIfNeeded];
      s->overlay_view = overlay;
      s->icon_view = iconView;
      nv_splash_refresh_metrics_main_locked(s);
      pthread_mutex_unlock(&s->mu);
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
  NvSplashAppleState *s = nv_state_from_handle(handle);
  if (s == nil) return;
  @autoreleasepool {
    BOOL dismissed = NO;
    pthread_mutex_lock(&s->mu);
    if (atomic_load_explicit(&s->state, memory_order_acquire) == NV_SPLASH_STATE_VISIBLE &&
        !s->hold_manual && !s->auto_hide_prevented) {
      atomic_store_explicit(&s->state, NV_SPLASH_STATE_HIDDEN, memory_order_release);
      s->cached_metrics.visible = 0u;
      dismissed = YES;
    }
    pthread_mutex_unlock(&s->mu);
    if (dismissed) {
      nv_splash_run_on_main_async(^{
        if (atomic_load_explicit(&s->destroyed, memory_order_acquire) == 0u)
          nv_splash_remove_overlay_main(s);
      });
    }
  }
}

void nv_splash_apple_notify_first_frame(void) {
  nv_splash_apple_notify_first_frame_handle(nv_splash_apple_shared());
}

void nv_splash_apple_force_hide_handle(NvSplashAppleHandle *handle) {
  NvSplashAppleState *s = nv_state_from_handle(handle);
  if (s == nil) return;
  @autoreleasepool {
    pthread_mutex_lock(&s->mu);
    atomic_store_explicit(&s->state, NV_SPLASH_STATE_HIDDEN, memory_order_release);
    s->cached_metrics.visible = 0u;
    pthread_mutex_unlock(&s->mu);
    nv_splash_run_on_main_async(^{
      if (atomic_load_explicit(&s->destroyed, memory_order_acquire) == 0u)
        nv_splash_remove_overlay_main(s);
    });
  }
}

void nv_splash_apple_force_hide(void) {
  nv_splash_apple_force_hide_handle(nv_splash_apple_shared());
}

int32_t nv_splash_apple_prevent_auto_hide(NvSplashAppleHandle *handle) {
  NvSplashAppleState *s = nv_state_from_handle(handle);
  if (s == nil) return NV_SPLASH_APPLE_INVALID_ARG;
  pthread_mutex_lock(&s->mu);
  s->auto_hide_prevented = YES;
  pthread_mutex_unlock(&s->mu);
  return NV_SPLASH_APPLE_OK;
}

int32_t nv_splash_apple_hide(
    NvSplashAppleHandle *handle, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  NvSplashAppleState *s = nv_state_from_handle(handle);
  if (s == nil || !nv_splash_is_valid_exit(kind, duration_ms, scale_x1000)) {
    return NV_SPLASH_APPLE_INVALID_ARG;
  }
  @autoreleasepool {
    pthread_mutex_lock(&s->mu);
    const uint8_t cur = atomic_load_explicit(&s->state, memory_order_acquire);
    if (cur == NV_SPLASH_STATE_HIDING || cur == NV_SPLASH_STATE_HIDDEN) {
      pthread_mutex_unlock(&s->mu);
      return NV_SPLASH_APPLE_OK;
    }
    if (kind == NV_EXIT_KIND_INSTANT || duration_ms == 0u) {
      atomic_store_explicit(&s->state, NV_SPLASH_STATE_HIDDEN, memory_order_release);
      s->cached_metrics.visible = 0u;
      pthread_mutex_unlock(&s->mu);
      nv_splash_run_on_main_async(^{
        if (atomic_load_explicit(&s->destroyed, memory_order_acquire) == 0u)
          nv_splash_remove_overlay_main(s);
      });
      return NV_SPLASH_APPLE_OK;
    }
    atomic_store_explicit(&s->state, NV_SPLASH_STATE_HIDING, memory_order_release);
    s->cached_metrics.visible = 1u;
    pthread_mutex_unlock(&s->mu);

    const NSTimeInterval durationSec = ((NSTimeInterval)duration_ms) / 1000.0;
    const CGFloat targetScale = (CGFloat)nv_splash_scale_from_x1000(scale_x1000);
    nv_splash_run_on_main_async(^{
      if (atomic_load_explicit(&s->destroyed, memory_order_acquire) != 0u) return;
      const BOOL reduceMotion = nv_splash_reduce_motion_on_main(s);
#if defined(NV_SPLASH_HAS_UIKIT)
      pthread_mutex_lock(&s->mu);
      UIView *overlay = s->overlay_view;
      pthread_mutex_unlock(&s->mu);
      if (overlay == nil) { nv_splash_schedule_finish(s, duration_ms); return; }
      overlay.userInteractionEnabled = NO;
      [UIView animateWithDuration:durationSec delay:0.0 options:UIViewAnimationOptionCurveEaseOut
          animations:^{
            overlay.alpha = 0.0;
            if (kind == NV_EXIT_KIND_SCALE_FADE && !reduceMotion)
              overlay.transform = CGAffineTransformMakeScale(targetScale, targetScale);
          }
          completion:^(__unused BOOL finished) {
            if (atomic_load_explicit(&s->destroyed, memory_order_acquire) == 0u)
              nv_splash_remove_overlay_main(s);
          }];
      nv_splash_schedule_finish(s, duration_ms + 80u);
#elif defined(NV_SPLASH_HAS_APPKIT)
      pthread_mutex_lock(&s->mu);
      NvSplashMacOverlayView *overlay = s->overlay_view;
      pthread_mutex_unlock(&s->mu);
      if (overlay == nil) { nv_splash_schedule_finish(s, duration_ms); return; }
      overlay.passThroughInput = YES;
      if (kind == NV_EXIT_KIND_SCALE_FADE && !reduceMotion && overlay.layer != nil) {
        CALayer *layer = overlay.layer;
        const NSRect frame = overlay.frame;
        [CATransaction begin];
        [CATransaction setDisableActions:YES];
        layer.anchorPoint = CGPointMake(0.5, 0.5);
        layer.position = CGPointMake(NSMidX(frame), NSMidY(frame));
        [CATransaction commit];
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
        if (atomic_load_explicit(&s->destroyed, memory_order_acquire) == 0u)
          nv_splash_remove_overlay_main(s);
      }];
      /* Safety fallback for offscreen/minimized NSWindows where AppKit omits completionHandler. */
      nv_splash_schedule_finish(s, duration_ms + 80u);
#else
      nv_splash_remove_overlay_main(s);
#endif
    });
    return NV_SPLASH_APPLE_OK;
  }
}

int32_t nv_splash_apple_state(NvSplashAppleHandle *handle, uint8_t *out_state) {
  NvSplashAppleState *s = nv_state_from_handle(handle);
  if (s == nil || out_state == NULL) return NV_SPLASH_APPLE_INVALID_ARG;
  *out_state = atomic_load_explicit(&s->state, memory_order_acquire);
  return NV_SPLASH_APPLE_OK;
}

int32_t nv_splash_apple_metrics(NvSplashAppleHandle *handle, NvSplashAppleMetrics *out_metrics) {
  NvSplashAppleState *s = nv_state_from_handle(handle);
  if (s == nil || out_metrics == NULL) return NV_SPLASH_APPLE_INVALID_ARG;
  @autoreleasepool {
    pthread_mutex_lock(&s->mu);
    if ([NSThread isMainThread]) nv_splash_refresh_metrics_main_locked(s);
    else s->cached_metrics.visible =
        (atomic_load_explicit(&s->state, memory_order_acquire) != NV_SPLASH_STATE_HIDDEN) ? 1u : 0u;
    *out_metrics = s->cached_metrics;
    pthread_mutex_unlock(&s->mu);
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
  NvSplashAppleState *s = nv_state_from_handle(handle);
  if (s == nil) return;
  atomic_store_explicit(&s->reduce_motion_override, override_value, memory_order_release);
}
