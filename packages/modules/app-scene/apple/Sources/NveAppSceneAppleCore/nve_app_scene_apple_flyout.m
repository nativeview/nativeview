#import "nve_app_scene_apple_core_internal.h"

#import <stdlib.h>

#ifdef NVE_APP_SCENE_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct in Cargo-compiled builds (`[INV:os-module-single-source]`). */
#define NveAsAppleFlyoutPanel NveAsAppleRustFlyoutPanel
#define NveAsAppleFlyoutState NveAsAppleRustFlyoutState
#endif

#if TARGET_OS_OSX

/* Non-activating borderless NSPanel subclass that still accepts keyboard input (canBecomeKeyWindow). */
@interface NveAsAppleFlyoutPanel : NSPanel
@end

@implementation NveAsAppleFlyoutPanel
- (BOOL)canBecomeKeyWindow {
  return YES;
}
- (BOOL)canBecomeMainWindow {
  return NO;
}
@end

@interface NveAsAppleFlyoutState : NSObject <NSWindowDelegate, NSPopoverDelegate>
@property(nonatomic, weak) NveAsAppleCoreState* core;
@property(nonatomic, assign) uint32_t surfaceId;
@property(nonatomic, assign) NveAsAppleFlyoutConfig config;
@property(nonatomic, strong, nullable) NveAsAppleFlyoutPanel* panel;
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

@implementation NveAsAppleFlyoutState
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
  if (self.config.dismiss_policy != NVE_AS_DISMISS_TRANSIENT || self.panel == nil) return;
  __weak NveAsAppleFlyoutState* weakSelf = self;
  const NSEventMask mask =
      NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown;
  self.globalMonitor = [NSEvent addGlobalMonitorForEventsMatchingMask:mask
                                                              handler:^(NSEvent* event) {
    (void)event;
    NveAsAppleFlyoutState* strongSelf = weakSelf;
    if (strongSelf == nil || !strongSelf.visible) return;
    const NSPoint loc = [NSEvent mouseLocation];
    const double ph = nve_as_primary_height_main();
    (void)[strongSelf handleOutsideClickAtTopLeftX:(float)loc.x
                                                 y:(float)(ph - loc.y)
                                     clickedWindow:nil];
  }];
  self.localMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:mask
                                                            handler:^NSEvent*(NSEvent* event) {
    NveAsAppleFlyoutState* strongSelf = weakSelf;
    if (strongSelf != nil && strongSelf.visible) {
      const NSPoint loc = [NSEvent mouseLocation];
      const double ph = nve_as_primary_height_main();
      (void)[strongSelf handleOutsideClickAtTopLeftX:(float)loc.x
                                                   y:(float)(ph - loc.y)
                                       clickedWindow:event.window];
    }
    return event;
  }];
}

- (BOOL)handleOutsideClickAtTopLeftX:(float)x y:(float)y clickedWindow:(nullable NSWindow*)win {
  if (!self.visible || self.hiding || self.config.dismiss_policy != NVE_AS_DISMISS_TRANSIENT) {
    return NO;
  }
  if (win != nil && (win == self.panel || win == self.ignoredStatusWindow)) {
    return NO;
  }
  if (self.panel != nil) {
    const double ph = nve_as_primary_height_main();
    double cx = 0.0, cy = 0.0;
    nve_as_apple_top_left_to_cocoa_rect(x, y, 0.0f, 0.0f, ph, &cx, &cy, NULL, NULL);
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
  if (!self.visible || self.hiding || self.config.dismiss_policy != NVE_AS_DISMISS_TRANSIENT) {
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

static NSRectEdge nve_as_popover_edge(uint8_t preferred_edge) {
  switch (preferred_edge) {
    case NVE_AS_EDGE_TOP: return NSRectEdgeMaxY;
    case NVE_AS_EDGE_LEFT: return NSRectEdgeMinX;
    case NVE_AS_EDGE_RIGHT: return NSRectEdgeMaxX;
    case NVE_AS_EDGE_BOTTOM:
    case NVE_AS_EDGE_AUTO:
    default: return NSRectEdgeMinY;
  }
}

NveAsAppleFlyout* nve_as_apple_flyout_create(
    NveAsAppleCore* core,
    uint32_t surface_id,
    const NveAsAppleFlyoutConfig* cfg,
    void* content_nsview,
    void* ignored_status_window) {
  if (cfg == NULL || surface_id == 0u) return NULL;
  const NveAsAppleFlyoutConfig copy = *cfg;
  NveAsAppleCoreState* core_st = nve_as_state(core);
  __block NveAsAppleFlyoutState* st = nil;
  if (!nve_as_run_on_main_sync(^{
        st = [[NveAsAppleFlyoutState alloc] init];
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

        if (copy.chrome == NVE_AS_CHROME_ATTACHED_POPOVER) {
          NSPopover* pop = [[NSPopover alloc] init];
          pop.behavior = (copy.dismiss_policy == NVE_AS_DISMISS_TRANSIENT)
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

        const double ph = nve_as_primary_height_main();
        double cx = (double)copy.x, cy = (double)copy.y, cw = (double)w, ch = (double)h;
        if (ph > 0.0) {
          nve_as_apple_top_left_to_cocoa_rect(copy.x, copy.y, (float)w, (float)h, ph, &cx, &cy, &cw,
                                              &ch);
        }
        const NSWindowStyleMask mask =
            NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel;
        NveAsAppleFlyoutPanel* panel =
            [[NveAsAppleFlyoutPanel alloc] initWithContentRect:NSMakeRect(cx, cy, cw, ch)
                                                     styleMask:mask
                                                       backing:NSBackingStoreBuffered
                                                         defer:NO];
        panel.releasedWhenClosed = NO;
        panel.hasShadow = YES;
        panel.delegate = st;
        nve_as_apply_window_behavior(panel, copy.follow_active_space, 1u);

        const BOOL wants_vfx = (copy.material == NVE_AS_MATERIAL_POPOVER_VIBRANCY ||
                                copy.material == NVE_AS_MATERIAL_WINDOW_BACKDROP);
        const BOOL wants_transparent = wants_vfx || copy.material == NVE_AS_MATERIAL_TRANSPARENT;
        panel.opaque = !wants_transparent;
        panel.backgroundColor =
            wants_transparent ? [NSColor clearColor] : [NSColor windowBackgroundColor];

        if (wants_vfx) {
          NSVisualEffectView* vfx =
              [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, cw, ch)];
          vfx.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
          vfx.material = nve_as_vfx_material(copy.material);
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
  return st != nil ? (NveAsAppleFlyout*)CFBridgingRetain(st) : NULL;
}

void nve_as_apple_flyout_set_ignored_window(
    NveAsAppleFlyout* flyout,
    void* ignored_status_window) {
  if (flyout == NULL) return;
  NveAsAppleFlyoutState* st = (__bridge NveAsAppleFlyoutState*)flyout;
  (void)nve_as_run_on_main_sync(^{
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

void nve_as_apple_flyout_set_frame(
    NveAsAppleFlyout* flyout,
    float x,
    float y,
    float width,
    float height) {
  if (flyout == NULL || width <= 0.0f || height <= 0.0f) return;
  NveAsAppleFlyoutState* st = (__bridge NveAsAppleFlyoutState*)flyout;
  (void)nve_as_run_on_main_sync(^{
    if (st.popover != nil) {
      st.popover.contentSize = NSMakeSize((CGFloat)width, (CGFloat)height);
      return;
    }
    if (st.panel == nil) return;
    const double ph = nve_as_primary_height_main();
    double cx = (double)x, cy = (double)y, cw = (double)width, ch = (double)height;
    if (ph > 0.0) {
      nve_as_apple_top_left_to_cocoa_rect(x, y, width, height, ph, &cx, &cy, &cw, &ch);
    }
    [st.panel setFrame:NSMakeRect(cx, cy, cw, ch) display:st.visible];
  });
}

int32_t nve_as_apple_flyout_show(
    NveAsAppleFlyout* flyout,
    void* positioning_anchor,
    float rel_x,
    float rel_y,
    float rel_w,
    float rel_h,
    uint8_t preferred_edge) {
  if (flyout == NULL) return NVE_AS_APPLE_INVALID_ARG;
  NveAsAppleFlyoutState* st = (__bridge NveAsAppleFlyoutState*)flyout;
  __block int32_t rc = NVE_AS_APPLE_OK;
  if (!nve_as_run_on_main_sync(^{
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
            rc = NVE_AS_APPLE_INVALID_ARG;
            return;
          }
          const NSRect rect = (rel_w > 0.0f && rel_h > 0.0f)
                                  ? NSMakeRect(rel_x, rel_y, rel_w, rel_h)
                                  : view.bounds;
          st.visible = YES;
          [st.popover showRelativeToRect:rect
                                  ofView:view
                           preferredEdge:nve_as_popover_edge(preferred_edge)];
          return;
        }
        if (st.panel == nil) {
          rc = NVE_AS_APPLE_INTERNAL_ERROR;
          return;
        }
        st.visible = YES;
        [st.panel makeKeyAndOrderFront:nil];
        [st installMonitors];
      })) {
    return NVE_AS_APPLE_UNSUPPORTED;
  }
  return rc;
}

void nve_as_apple_flyout_hide(NveAsAppleFlyout* flyout) {
  if (flyout == NULL) return;
  NveAsAppleFlyoutState* st = (__bridge NveAsAppleFlyoutState*)flyout;
  (void)nve_as_run_on_main_sync(^{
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

void nve_as_apple_flyout_destroy(NveAsAppleFlyout* flyout) {
  if (flyout == NULL) return;
  NveAsAppleFlyoutState* st = (__bridge NveAsAppleFlyoutState*)flyout;
  (void)nve_as_run_on_main_sync(^{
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

void* nve_as_apple_flyout_nswindow(const NveAsAppleFlyout* flyout) {
  return flyout != NULL ? (__bridge void*)((__bridge NveAsAppleFlyoutState*)flyout).panel : NULL;
}

void* nve_as_apple_flyout_visual_effect_view(const NveAsAppleFlyout* flyout) {
  return flyout != NULL ? (__bridge void*)((__bridge NveAsAppleFlyoutState*)flyout).visualEffectView
                        : NULL;
}

void* nve_as_apple_flyout_nspopover(const NveAsAppleFlyout* flyout) {
  return flyout != NULL ? (__bridge void*)((__bridge NveAsAppleFlyoutState*)flyout).popover : NULL;
}

uint8_t nve_as_apple_flyout_is_visible(const NveAsAppleFlyout* flyout) {
  return (flyout != NULL && ((__bridge NveAsAppleFlyoutState*)flyout).visible) ? 1u : 0u;
}

uint8_t nve_as_apple_flyout_simulate_outside_click_for_test(
    NveAsAppleFlyout* flyout,
    float top_left_x,
    float top_left_y,
    void* clicked_nswindow) {
  if (flyout == NULL) return 0u;
  NveAsAppleFlyoutState* st = (__bridge NveAsAppleFlyoutState*)flyout;
  __block BOOL dismissed = NO;
  (void)nve_as_run_on_main_sync(^{
    NSWindow* win = clicked_nswindow != NULL ? (__bridge NSWindow*)clicked_nswindow : nil;
    dismissed = [st handleOutsideClickAtTopLeftX:top_left_x y:top_left_y clickedWindow:win];
  });
  return dismissed ? 1u : 0u;
}

uint8_t nve_as_apple_flyout_simulate_resign_key_for_test(NveAsAppleFlyout* flyout) {
  if (flyout == NULL) return 0u;
  NveAsAppleFlyoutState* st = (__bridge NveAsAppleFlyoutState*)flyout;
  __block BOOL dismissed = NO;
  (void)nve_as_run_on_main_sync(^{
    dismissed = [st handleResignKey];
  });
  return dismissed ? 1u : 0u;
}

void nve_as_apple_configure_nswindow_for_flyout(
    void* ns_window,
    uint8_t material,
    uint8_t follow_active_space,
    uint8_t is_floating_panel) {
  if (ns_window == NULL) return;
  (void)nve_as_run_on_main_sync(^{
    NSWindow* win = (__bridge NSWindow*)ns_window;
    nve_as_apply_window_behavior(win, follow_active_space, is_floating_panel);
    const BOOL wants_vfx = (material == NVE_AS_MATERIAL_POPOVER_VIBRANCY ||
                            material == NVE_AS_MATERIAL_WINDOW_BACKDROP);
    const BOOL wants_transparent = wants_vfx || material == NVE_AS_MATERIAL_TRANSPARENT;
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
          existing.material = nve_as_vfx_material(material);
          existing.frame = content.frame;
        } else {
          NSVisualEffectView* vfx = [[NSVisualEffectView alloc] initWithFrame:content.frame];
          vfx.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
          vfx.material = nve_as_vfx_material(material);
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

void nve_as_apple_set_nswindow_position_top_left(
    void* ns_window,
    float x,
    float y,
    float width,
    float height) {
  if (ns_window == NULL || width <= 0.0f || height <= 0.0f) return;
  (void)nve_as_run_on_main_sync(^{
    NSWindow* win = (__bridge NSWindow*)ns_window;
    const double ph = nve_as_primary_height_main();
    if (ph <= 0.0) return;
    double cx = 0.0, cy = 0.0, cw = 0.0, ch = 0.0;
    nve_as_apple_top_left_to_cocoa_rect(x, y, width, height, ph, &cx, &cy, &cw, &ch);
    [win setFrame:NSMakeRect(cx, cy, cw, ch) display:YES];
  });
}

void* nve_as_apple_nswindow_from_nsview(void* ns_view) {
  if (ns_view == NULL) return NULL;
  __block void* win = NULL;
  (void)nve_as_run_on_main_sync(^{
    id obj = (__bridge id)ns_view;
    if ([obj isKindOfClass:[NSView class]]) {
      win = (__bridge void*)((NSView*)obj).window;
    }
  });
  return win;
}

#else /* !TARGET_OS_OSX */

struct NveAsAppleFlyout { uint8_t dummy; };

NveAsAppleFlyout* nve_as_apple_flyout_create(
    NveAsAppleCore* c, uint32_t s, const NveAsAppleFlyoutConfig* cfg, void* v, void* w) {
  (void)c; (void)s; (void)cfg; (void)v; (void)w;
  return NULL;
}
void nve_as_apple_flyout_set_ignored_window(NveAsAppleFlyout* f, void* w) { (void)f; (void)w; }
void nve_as_apple_flyout_set_frame(NveAsAppleFlyout* f, float x, float y, float w, float h) {
  (void)f; (void)x; (void)y; (void)w; (void)h;
}
int32_t nve_as_apple_flyout_show(
    NveAsAppleFlyout* f, void* v, float x, float y, float w, float h, uint8_t e) {
  (void)f; (void)v; (void)x; (void)y; (void)w; (void)h; (void)e;
  return NVE_AS_APPLE_UNSUPPORTED;
}
void nve_as_apple_flyout_hide(NveAsAppleFlyout* f) { (void)f; }
void nve_as_apple_flyout_destroy(NveAsAppleFlyout* f) { free(f); }
void* nve_as_apple_flyout_nswindow(const NveAsAppleFlyout* f) { (void)f; return NULL; }
void* nve_as_apple_flyout_visual_effect_view(const NveAsAppleFlyout* f) { (void)f; return NULL; }
void* nve_as_apple_flyout_nspopover(const NveAsAppleFlyout* f) { (void)f; return NULL; }
uint8_t nve_as_apple_flyout_is_visible(const NveAsAppleFlyout* f) { (void)f; return 0u; }
uint8_t nve_as_apple_flyout_simulate_outside_click_for_test(
    NveAsAppleFlyout* f, float x, float y, void* w) {
  (void)f; (void)x; (void)y; (void)w;
  return 0u;
}
uint8_t nve_as_apple_flyout_simulate_resign_key_for_test(NveAsAppleFlyout* f) {
  (void)f;
  return 0u;
}
void nve_as_apple_configure_nswindow_for_flyout(void* w, uint8_t m, uint8_t f, uint8_t p) {
  (void)w; (void)m; (void)f; (void)p;
}
void nve_as_apple_set_nswindow_position_top_left(void* w, float x, float y, float ww, float hh) {
  (void)w; (void)x; (void)y; (void)ww; (void)hh;
}
void* nve_as_apple_nswindow_from_nsview(void* v) { (void)v; return NULL; }

#endif
