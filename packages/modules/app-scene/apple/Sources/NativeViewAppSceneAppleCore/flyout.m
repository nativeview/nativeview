#import "internal.h"

#import <stdlib.h>

#ifdef NV_APP_SCENE_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct in Cargo-compiled builds (`[INV:os-module-single-source]`). */
#define NvAsAppleFlyoutPanel NvAsAppleRustFlyoutPanel
#define NvAsAppleFlyoutState NvAsAppleRustFlyoutState
#endif

#if TARGET_OS_OSX

/* Non-activating borderless NSPanel subclass that still accepts keyboard input (canBecomeKeyWindow). */
@interface NvAsAppleFlyoutPanel : NSPanel
@end

@implementation NvAsAppleFlyoutPanel
- (BOOL)canBecomeKeyWindow {
  return YES;
}
- (BOOL)canBecomeMainWindow {
  return NO;
}
@end

@interface NvAsAppleFlyoutState : NSObject <NSWindowDelegate, NSPopoverDelegate>
@property(nonatomic, weak) NvAsAppleCoreState* core;
@property(nonatomic, assign) uint32_t surfaceId;
@property(nonatomic, assign) NvAsAppleFlyoutConfig config;
@property(nonatomic, strong, nullable) NvAsAppleFlyoutPanel* panel;
@property(nonatomic, strong, nullable) NSVisualEffectView* visualEffectView;
@property(nonatomic, strong, nullable) NSPopover* popover;
@property(nonatomic, weak, nullable) NSView* contentView;
@property(nonatomic, weak, nullable) NSWindow* ignoredStatusWindow;
@property(nonatomic, strong, nullable) id globalMonitor;
@property(nonatomic, strong, nullable) id localMonitor;
@property(nonatomic, assign) BOOL visible;
@property(nonatomic, assign) BOOL hiding;
- (void)removeMonitors;
- (void)installMonitors;
- (BOOL)handleOutsideClickAtTopLeftX:(float)x y:(float)y clickedWindow:(nullable NSWindow*)win;
- (BOOL)handleResignKey;
@end

@implementation NvAsAppleFlyoutState
- (void)removeMonitors {
  if (self.globalMonitor != nil) {
    [NSEvent removeMonitor:self.globalMonitor];
    self.globalMonitor = nil;
  }
  if (self.localMonitor != nil) {
    [NSEvent removeMonitor:self.localMonitor];
    self.localMonitor = nil;
  }
}

- (void)installMonitors {
  [self removeMonitors];
  if (self.config.dismiss_policy != NV_AS_DISMISS_TRANSIENT || self.panel == nil) return;
  __weak NvAsAppleFlyoutState* weakSelf = self;
  const NSEventMask mask =
      NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown;
  self.globalMonitor = [NSEvent addGlobalMonitorForEventsMatchingMask:mask
                                                              handler:^(NSEvent* event) {
    (void)event;
    NvAsAppleFlyoutState* strongSelf = weakSelf;
    if (strongSelf == nil || !strongSelf.visible) return;
    const NSPoint loc = [NSEvent mouseLocation];
    const double ph = nv_as_primary_height_main();
    (void)[strongSelf handleOutsideClickAtTopLeftX:(float)loc.x
                                                 y:(float)(ph - loc.y)
                                     clickedWindow:nil];
  }];
  self.localMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:mask
                                                            handler:^NSEvent*(NSEvent* event) {
    NvAsAppleFlyoutState* strongSelf = weakSelf;
    if (strongSelf != nil && strongSelf.visible) {
      const NSPoint loc = [NSEvent mouseLocation];
      const double ph = nv_as_primary_height_main();
      (void)[strongSelf handleOutsideClickAtTopLeftX:(float)loc.x
                                                   y:(float)(ph - loc.y)
                                       clickedWindow:event.window];
    }
    return event;
  }];
}

- (BOOL)handleOutsideClickAtTopLeftX:(float)x y:(float)y clickedWindow:(nullable NSWindow*)win {
  if (!self.visible || self.hiding || self.config.dismiss_policy != NV_AS_DISMISS_TRANSIENT) {
    return NO;
  }
  if (win != nil && (win == self.panel || win == self.ignoredStatusWindow)) {
    return NO;
  }
  if (self.panel != nil) {
    const double ph = nv_as_primary_height_main();
    double cx = 0.0, cy = 0.0;
    nv_as_apple_top_left_to_cocoa_rect(x, y, 0.0f, 0.0f, ph, &cx, &cy, NULL, NULL);
    const NSPoint pt = NSMakePoint(cx, cy);
    if (NSPointInRect(pt, self.panel.frame)) return NO;
    if (self.ignoredStatusWindow != nil && NSPointInRect(pt, self.ignoredStatusWindow.frame)) {
      return NO;
    }
  }
  self.hiding = YES;
  self.visible = NO;
  [self removeMonitors];
  [self.panel orderOut:nil];
  self.hiding = NO;
  [self.core emitFlyoutDismissed:self.surfaceId hasPoint:YES x:x y:y];
  return YES;
}

- (BOOL)handleResignKey {
  if (!self.visible || self.hiding || self.config.dismiss_policy != NV_AS_DISMISS_TRANSIENT) {
    return NO;
  }
  self.hiding = YES;
  self.visible = NO;
  [self removeMonitors];
  [self.panel orderOut:nil];
  self.hiding = NO;
  [self.core emitFlyoutDismissed:self.surfaceId hasPoint:NO x:0.0f y:0.0f];
  return YES;
}

- (void)windowDidResignKey:(NSNotification*)note {
  (void)note;
  (void)[self handleResignKey];
}

- (void)popoverDidClose:(NSNotification*)note {
  (void)note;
  if (self.hiding || !self.visible) return;
  self.visible = NO;
  [self.core emitFlyoutDismissed:self.surfaceId hasPoint:NO x:0.0f y:0.0f];
}
@end

static NSRectEdge nv_as_popover_edge(uint8_t preferred_edge) {
  switch (preferred_edge) {
    case NV_AS_EDGE_TOP: return NSRectEdgeMaxY;
    case NV_AS_EDGE_LEFT: return NSRectEdgeMinX;
    case NV_AS_EDGE_RIGHT: return NSRectEdgeMaxX;
    case NV_AS_EDGE_BOTTOM:
    case NV_AS_EDGE_AUTO:
    default: return NSRectEdgeMinY;
  }
}

NvAsAppleFlyout* nv_as_apple_flyout_create(
    NativeViewAsAppleCore* core,
    uint32_t surface_id,
    const NvAsAppleFlyoutConfig* cfg,
    void* content_nsview,
    void* ignored_status_window) {
  if (cfg == NULL || surface_id == 0u) return NULL;
  const NvAsAppleFlyoutConfig copy = *cfg;
  NvAsAppleCoreState* core_st = nv_as_state(core);
  __block NvAsAppleFlyoutState* st = nil;
  if (!nv_as_run_on_main_sync(^{
        st = [[NvAsAppleFlyoutState alloc] init];
        st.core = core_st;
        st.surfaceId = surface_id;
        st.config = copy;
        st.contentView = content_nsview != NULL ? (__bridge NSView*)content_nsview : nil;
        if (ignored_status_window != NULL) {
          id raw = (__bridge id)ignored_status_window;
          if ([raw isKindOfClass:[NSWindow class]]) st.ignoredStatusWindow = (NSWindow*)raw;
        }
        const CGFloat w = copy.width > 0.0f ? (CGFloat)copy.width : 320.0;
        const CGFloat h = copy.height > 0.0f ? (CGFloat)copy.height : 240.0;
        const CGFloat radius = copy.corner_radius > 0.0f ? (CGFloat)copy.corner_radius : 10.0;

        if (copy.chrome == NV_AS_CHROME_ATTACHED_POPOVER) {
          NSPopover* pop = [[NSPopover alloc] init];
          pop.behavior = (copy.dismiss_policy == NV_AS_DISMISS_TRANSIENT)
                             ? NSPopoverBehaviorTransient
                             : NSPopoverBehaviorApplicationDefined;
          pop.animates = YES;
          pop.contentSize = NSMakeSize(w, h);
          pop.delegate = st;
          NSViewController* vc = [[NSViewController alloc] init];
          NSView* host = st.contentView != nil ? st.contentView
                                               : [[NSView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
          host.frame = NSMakeRect(0, 0, w, h);
          vc.view = host;
          pop.contentViewController = vc;
          st.popover = pop;
          return;
        }

        const double ph = nv_as_primary_height_main();
        double cx = (double)copy.x, cy = (double)copy.y, cw = (double)w, ch = (double)h;
        if (ph > 0.0) {
          nv_as_apple_top_left_to_cocoa_rect(copy.x, copy.y, (float)w, (float)h, ph, &cx, &cy, &cw,
                                              &ch);
        }
        const NSWindowStyleMask mask =
            NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel;
        NvAsAppleFlyoutPanel* panel =
            [[NvAsAppleFlyoutPanel alloc] initWithContentRect:NSMakeRect(cx, cy, cw, ch)
                                                     styleMask:mask
                                                       backing:NSBackingStoreBuffered
                                                         defer:NO];
        panel.releasedWhenClosed = NO;
        panel.hasShadow = YES;
        panel.delegate = st;
        nv_as_apply_window_behavior(panel, copy.follow_active_space, 1u);

        const BOOL wants_vfx = (copy.material == NV_AS_MATERIAL_POPOVER_VIBRANCY ||
                                copy.material == NV_AS_MATERIAL_WINDOW_BACKDROP);
        const BOOL wants_transparent = wants_vfx || copy.material == NV_AS_MATERIAL_TRANSPARENT;
        panel.opaque = !wants_transparent;
        panel.backgroundColor =
            wants_transparent ? [NSColor clearColor] : [NSColor windowBackgroundColor];

        if (wants_vfx) {
          NSVisualEffectView* vfx =
              [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, cw, ch)];
          vfx.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
          vfx.material = nv_as_vfx_material(copy.material);
          vfx.blendingMode = NSVisualEffectBlendingModeBehindWindow;
          vfx.state = NSVisualEffectStateActive;
          vfx.wantsLayer = YES;
          vfx.layer.cornerRadius = radius;
          vfx.layer.masksToBounds = YES;
          if (st.contentView != nil) {
            st.contentView.frame = vfx.bounds;
            st.contentView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
            [vfx addSubview:st.contentView];
          }
          panel.contentView = vfx;
          st.visualEffectView = vfx;
        } else if (st.contentView != nil) {
          st.contentView.frame = NSMakeRect(0, 0, cw, ch);
          st.contentView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
          panel.contentView = st.contentView;
        }
        st.panel = panel;
      })) {
    return NULL;
  }
  return st != nil ? (NvAsAppleFlyout*)CFBridgingRetain(st) : NULL;
}

void nv_as_apple_flyout_set_ignored_window(
    NvAsAppleFlyout* flyout,
    void* ignored_status_window) {
  if (flyout == NULL) return;
  NvAsAppleFlyoutState* st = (__bridge NvAsAppleFlyoutState*)flyout;
  (void)nv_as_run_on_main_sync(^{
    if (ignored_status_window == NULL) {
      st.ignoredStatusWindow = nil;
      return;
    }
    id raw = (__bridge id)ignored_status_window;
    if ([raw isKindOfClass:[NSWindow class]]) {
      st.ignoredStatusWindow = (NSWindow*)raw;
    } else if ([raw isKindOfClass:[NSStatusItem class]]) {
      st.ignoredStatusWindow = ((NSStatusItem*)raw).button.window;
    } else if ([raw isKindOfClass:[NSView class]]) {
      st.ignoredStatusWindow = ((NSView*)raw).window;
    } else {
      st.ignoredStatusWindow = nil;
    }
  });
}

void nv_as_apple_flyout_apply_morph(
    NvAsAppleFlyout* flyout, float x, float y, float width, float height,
    float corner_radius, float vibrancy_alpha) {
  if (flyout == NULL || width <= 0.0f || height <= 0.0f) return;
  NvAsAppleFlyoutState* st = (__bridge NvAsAppleFlyoutState*)flyout;
  (void)nv_as_run_on_main_sync(^{
    if (st.popover != nil) {
      st.popover.contentSize = NSMakeSize((CGFloat)width, (CGFloat)height);
      return;
    }
    if (st.panel == nil) return;
    const double ph = nv_as_primary_height_main();
    double cx = (double)x, cy = (double)y, cw = (double)width, ch = (double)height;
    if (ph > 0.0) nv_as_apple_top_left_to_cocoa_rect(x, y, width, height, ph, &cx, &cy, &cw, &ch);
    [st.panel setFrame:NSMakeRect(cx, cy, cw, ch) display:st.visible];
    if (corner_radius >= 0.0f) {
      CALayer* layer = st.visualEffectView.layer ?: st.panel.contentView.layer;
      if (layer != nil) { layer.cornerRadius = (CGFloat)corner_radius; layer.cornerCurve = kCACornerCurveContinuous; }
    }
    if (vibrancy_alpha >= 0.0f) st.panel.alphaValue = (CGFloat)(vibrancy_alpha > 1.0f ? 1.0f : vibrancy_alpha);
  });
}

void nv_as_apple_flyout_set_frame(NvAsAppleFlyout* flyout, float x, float y, float width, float height) {
  nv_as_apple_flyout_apply_morph(flyout, x, y, width, height, -1.0f, -1.0f);
}

int32_t nv_as_apple_flyout_show(
    NvAsAppleFlyout* flyout,
    void* positioning_anchor,
    float rel_x,
    float rel_y,
    float rel_w,
    float rel_h,
    uint8_t preferred_edge) {
  if (flyout == NULL) return NV_AS_APPLE_INVALID_ARG;
  NvAsAppleFlyoutState* st = (__bridge NvAsAppleFlyoutState*)flyout;
  __block int32_t rc = NV_AS_APPLE_OK;
  if (!nv_as_run_on_main_sync(^{
        if (st.popover != nil) {
          NSView* view = nil;
          if (positioning_anchor != NULL) {
            id obj = (__bridge id)positioning_anchor;
            if ([obj isKindOfClass:[NSView class]]) {
              view = (NSView*)obj;
            } else if ([obj isKindOfClass:[NSStatusItem class]]) {
              view = ((NSStatusItem*)obj).button;
            } else if ([obj isKindOfClass:[NSWindow class]]) {
              view = ((NSWindow*)obj).contentView;
            }
          }
          if (view == nil) {
            rc = NV_AS_APPLE_INVALID_ARG;
            return;
          }
          const NSRect rect = (rel_w > 0.0f && rel_h > 0.0f)
                                  ? NSMakeRect(rel_x, rel_y, rel_w, rel_h)
                                  : view.bounds;
          st.visible = YES;
          [st.popover showRelativeToRect:rect
                                  ofView:view
                           preferredEdge:nv_as_popover_edge(preferred_edge)];
          return;
        }
        if (st.panel == nil) {
          rc = NV_AS_APPLE_INTERNAL_ERROR;
          return;
        }
        st.visible = YES;
        [st.panel makeKeyAndOrderFront:nil];
        [st installMonitors];
      })) {
    return NV_AS_APPLE_UNSUPPORTED;
  }
  return rc;
}

void nv_as_apple_flyout_hide(NvAsAppleFlyout* flyout) {
  if (flyout == NULL) return;
  NvAsAppleFlyoutState* st = (__bridge NvAsAppleFlyoutState*)flyout;
  (void)nv_as_run_on_main_sync(^{
    st.hiding = YES;
    st.visible = NO;
    [st removeMonitors];
    if (st.popover != nil && st.popover.isShown) {
      [st.popover performClose:nil];
    }
    if (st.panel != nil) {
      [st.panel orderOut:nil];
    }
    st.hiding = NO;
  });
}

void nv_as_apple_flyout_destroy(NvAsAppleFlyout* flyout) {
  if (flyout == NULL) return;
  NvAsAppleFlyoutState* st = (__bridge NvAsAppleFlyoutState*)flyout;
  (void)nv_as_run_on_main_sync(^{
    st.hiding = YES;
    st.visible = NO;
    [st removeMonitors];
    if (st.popover != nil) {
      st.popover.delegate = nil;
      if (st.popover.isShown) [st.popover close];
      st.popover.contentViewController = nil;
      st.popover = nil;
    }
    if (st.panel != nil) {
      st.panel.delegate = nil;
      st.panel.contentView = nil;
      [st.panel close];
      st.panel = nil;
    }
    st.visualEffectView = nil;
    st.contentView = nil;
    st.core = nil;
  });
  CFBridgingRelease((CFTypeRef)flyout);
}

void* nv_as_apple_flyout_nswindow(const NvAsAppleFlyout* flyout) {
  return flyout != NULL ? (__bridge void*)((__bridge NvAsAppleFlyoutState*)flyout).panel : NULL;
}

void* nv_as_apple_flyout_visual_effect_view(const NvAsAppleFlyout* flyout) {
  return flyout != NULL ? (__bridge void*)((__bridge NvAsAppleFlyoutState*)flyout).visualEffectView
                        : NULL;
}

void* nv_as_apple_flyout_nspopover(const NvAsAppleFlyout* flyout) {
  return flyout != NULL ? (__bridge void*)((__bridge NvAsAppleFlyoutState*)flyout).popover : NULL;
}

uint8_t nv_as_apple_flyout_is_visible(const NvAsAppleFlyout* flyout) {
  return (flyout != NULL && ((__bridge NvAsAppleFlyoutState*)flyout).visible) ? 1u : 0u;
}

uint8_t nv_as_apple_flyout_simulate_outside_click_for_test(
    NvAsAppleFlyout* flyout,
    float top_left_x,
    float top_left_y,
    void* clicked_nswindow) {
  if (flyout == NULL) return 0u;
  NvAsAppleFlyoutState* st = (__bridge NvAsAppleFlyoutState*)flyout;
  __block BOOL dismissed = NO;
  (void)nv_as_run_on_main_sync(^{
    NSWindow* win = clicked_nswindow != NULL ? (__bridge NSWindow*)clicked_nswindow : nil;
    dismissed = [st handleOutsideClickAtTopLeftX:top_left_x y:top_left_y clickedWindow:win];
  });
  return dismissed ? 1u : 0u;
}

uint8_t nv_as_apple_flyout_simulate_resign_key_for_test(NvAsAppleFlyout* flyout) {
  if (flyout == NULL) return 0u;
  NvAsAppleFlyoutState* st = (__bridge NvAsAppleFlyoutState*)flyout;
  __block BOOL dismissed = NO;
  (void)nv_as_run_on_main_sync(^{
    dismissed = [st handleResignKey];
  });
  return dismissed ? 1u : 0u;
}

void nv_as_apple_configure_nswindow_for_flyout(
    void* ns_window,
    uint8_t material,
    uint8_t follow_active_space,
    uint8_t is_floating_panel) {
  if (ns_window == NULL) return;
  (void)nv_as_run_on_main_sync(^{
    NSWindow* win = (__bridge NSWindow*)ns_window;
    nv_as_apply_window_behavior(win, follow_active_space, is_floating_panel);
    const BOOL wants_vfx = (material == NV_AS_MATERIAL_POPOVER_VIBRANCY ||
                            material == NV_AS_MATERIAL_WINDOW_BACKDROP);
    const BOOL wants_transparent = wants_vfx || material == NV_AS_MATERIAL_TRANSPARENT;
    if (wants_transparent) {
      win.opaque = NO;
      win.backgroundColor = [NSColor clearColor];
    }
    NSView* content = win.contentView;
    if (content == nil) return;
    if (wants_transparent) {
      content.wantsLayer = YES;
      if (content.layer != nil) {
        content.layer.opaque = NO;
        content.layer.backgroundColor = CGColorGetConstantColor(kCGColorClear);
        for (CALayer* sub in content.layer.sublayers) {
          sub.opaque = NO;
        }
      }
    }
    if (wants_vfx) {
      if (content.layer != nil) {
        content.layer.cornerRadius = 10.0;
        content.layer.masksToBounds = YES;
      }
      /* Place `NSVisualEffectView` BEHIND `content` inside `content.superview` so it never
       * covers `WinitView`'s own `CAMetalLayer` (B8). */
      NSView* host_parent = content.superview;
      if (host_parent != nil) {
        NSVisualEffectView* existing = nil;
        for (NSView* sib in host_parent.subviews) {
          if ([sib isKindOfClass:[NSVisualEffectView class]]) {
            existing = (NSVisualEffectView*)sib;
            break;
          }
        }
        if (existing != nil) {
          existing.material = nv_as_vfx_material(material);
          existing.frame = content.frame;
        } else {
          NSVisualEffectView* vfx = [[NSVisualEffectView alloc] initWithFrame:content.frame];
          vfx.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
          vfx.material = nv_as_vfx_material(material);
          vfx.blendingMode = NSVisualEffectBlendingModeBehindWindow;
          vfx.state = NSVisualEffectStateActive;
          vfx.wantsLayer = YES;
          vfx.layer.cornerRadius = 10.0;
          vfx.layer.masksToBounds = YES;
          [host_parent addSubview:vfx positioned:NSWindowBelow relativeTo:content];
        }
      }
    }
  });
}

void nv_as_apple_apply_nswindow_morph(
    void* ns_window, float x, float y, float width, float height,
    float corner_radius, float vibrancy_alpha) {
  if (ns_window == NULL || width <= 0.0f || height <= 0.0f) return;
  (void)nv_as_run_on_main_sync(^{
    NSWindow* win = (__bridge NSWindow*)ns_window;
    const double ph = nv_as_primary_height_main();
    if (ph > 0.0) {
      double cx = 0.0, cy = 0.0, cw = 0.0, ch = 0.0;
      nv_as_apple_top_left_to_cocoa_rect(x, y, width, height, ph, &cx, &cy, &cw, &ch);
      [win setFrame:NSMakeRect(cx, cy, cw, ch) display:YES];
    }
    if (corner_radius >= 0.0f && win.contentView.layer != nil) {
      win.contentView.layer.cornerRadius = (CGFloat)corner_radius;
      win.contentView.layer.cornerCurve = kCACornerCurveContinuous;
    }
    if (vibrancy_alpha >= 0.0f) win.alphaValue = (CGFloat)(vibrancy_alpha > 1.0f ? 1.0f : vibrancy_alpha);
  });
}

void nv_as_apple_set_nswindow_position_top_left(void* ns_window, float x, float y, float width, float height) {
  nv_as_apple_apply_nswindow_morph(ns_window, x, y, width, height, -1.0f, -1.0f);
}

void* nv_as_apple_nswindow_from_nsview(void* ns_view) {
  if (ns_view == NULL) return NULL;
  __block void* win = NULL;
  (void)nv_as_run_on_main_sync(^{
    id obj = (__bridge id)ns_view;
    if ([obj isKindOfClass:[NSView class]]) {
      win = (__bridge void*)((NSView*)obj).window;
    }
  });
  return win;
}

#else /* !TARGET_OS_OSX */

struct NvAsAppleFlyout { uint8_t dummy; };

NvAsAppleFlyout* nv_as_apple_flyout_create(NativeViewAsAppleCore* c, uint32_t s, const NvAsAppleFlyoutConfig* cfg, void* v, void* w) { (void)c; (void)s; (void)cfg; (void)v; (void)w; return NULL; }
void nv_as_apple_flyout_set_ignored_window(NvAsAppleFlyout* f, void* w) { (void)f; (void)w; }
void nv_as_apple_flyout_apply_morph(NvAsAppleFlyout* f, float x, float y, float w, float h, float r, float a) { (void)f; (void)x; (void)y; (void)w; (void)h; (void)r; (void)a; }
void nv_as_apple_flyout_set_frame(NvAsAppleFlyout* f, float x, float y, float w, float h) { (void)f; (void)x; (void)y; (void)w; (void)h; }
int32_t nv_as_apple_flyout_show(NvAsAppleFlyout* f, void* v, float x, float y, float w, float h, uint8_t e) { (void)f; (void)v; (void)x; (void)y; (void)w; (void)h; (void)e; return NV_AS_APPLE_UNSUPPORTED; }
void nv_as_apple_flyout_hide(NvAsAppleFlyout* f) { (void)f; }
void nv_as_apple_flyout_destroy(NvAsAppleFlyout* f) { free(f); }
void* nv_as_apple_flyout_nswindow(const NvAsAppleFlyout* f) { (void)f; return NULL; }
void* nv_as_apple_flyout_visual_effect_view(const NvAsAppleFlyout* f) { (void)f; return NULL; }
void* nv_as_apple_flyout_nspopover(const NvAsAppleFlyout* f) { (void)f; return NULL; }
uint8_t nv_as_apple_flyout_is_visible(const NvAsAppleFlyout* f) { (void)f; return 0u; }
uint8_t nv_as_apple_flyout_simulate_outside_click_for_test(NvAsAppleFlyout* f, float x, float y, void* w) { (void)f; (void)x; (void)y; (void)w; return 0u; }
uint8_t nv_as_apple_flyout_simulate_resign_key_for_test(NvAsAppleFlyout* f) { (void)f; return 0u; }
void nv_as_apple_configure_nswindow_for_flyout(void* w, uint8_t m, uint8_t f, uint8_t p) { (void)w; (void)m; (void)f; (void)p; }
void nv_as_apple_apply_nswindow_morph(void* w, float x, float y, float ww, float hh, float r, float a) { (void)w; (void)x; (void)y; (void)ww; (void)hh; (void)r; (void)a; }
void nv_as_apple_set_nswindow_position_top_left(void* w, float x, float y, float ww, float hh) { (void)w; (void)x; (void)y; (void)ww; (void)hh; }
void* nv_as_apple_nswindow_from_nsview(void* v) { (void)v; return NULL; }

#endif
