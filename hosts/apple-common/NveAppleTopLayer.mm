#import "NveAppleTopLayer.h"

#include <algorithm>

using nve::host::TopLayerPolicy;

@implementation NveAppleContentContainerView
#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }

- (NSView *)hitTest:(NSPoint)point {
  return self.nveInert ? nil : [super hitTest:point];
}

- (void)scrollWheel:(NSEvent *)event {
  if (!self.nveInert) [super scrollWheel:event];
}

- (BOOL)isAccessibilityElement { return NO; }

- (NSArray *)accessibilityChildren {
  return self.nveInert ? @[] : [super accessibilityChildren];
}
#else
- (void)setNveInert:(BOOL)nveInert {
  if (_nveInert == nveInert) return;
  _nveInert = nveInert;
  // Non-targetable and hidden from VoiceOver; controls keep their enabled look.
  self.userInteractionEnabled = !nveInert;
  self.accessibilityElementsHidden = nveInert;
  if (nveInert) [self endEditing:YES];
}
#endif
@end

@implementation NveAppleOverlayContainerView

- (BOOL)nveIsInActiveLayer:(NvePlatformView *)view {
  NvePlatformView *child = view;
  while (child != nil && child.superview != self) child = child.superview;
  if (child == nil) return NO;
  const NSUInteger i = [self.subviews indexOfObjectIdenticalTo:child];
  return i != NSNotFound && i >= self.nveActiveSubviewStart;
}

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }

- (NSView *)hitTest:(NSPoint)point {
  NSView *hit = [super hitTest:point];
  return hit == self ? nil : hit;
}

- (NSArray *)accessibilityChildren {
  NSArray *all = [super accessibilityChildren];
  if (self.nveActiveSubviewStart == 0u) return all;
  NSMutableArray *active = [NSMutableArray arrayWithCapacity:all.count];
  for (id child in all) {
    if (![child isKindOfClass:[NSView class]] || [self nveIsInActiveLayer:(NSView *)child]) [active addObject:child];
  }
  return active;
}
#else
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
  UIView *hit = [super hitTest:point withEvent:event];
  return hit == self ? nil : hit;
}
#endif
@end

@implementation NveAppleOverlayScrimView

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
    self.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
#else
    self.userInteractionEnabled = YES;  // swallows touches: nothing below is reachable
    self.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
#endif
  }
  return self;
}

- (void)setNveScrimRgba:(uint32_t)rgba {
  _nveScrimRgba = rgba;
#if TARGET_OS_OSX
  self.layer.backgroundColor = rgba != 0u ? nve::apple::color_from_rgba(rgba).CGColor : NSColor.clearColor.CGColor;
#else
  self.backgroundColor = rgba != 0u ? nve::apple::color_from_rgba(rgba) : UIColor.clearColor;
#endif
}

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
// Absorbed: the host decided the press on DOWN (`pressTopLayerAtPoint:hitView:`).
- (void)mouseDown:(NSEvent *)event { (void)event; }
- (void)rightMouseDown:(NSEvent *)event { (void)event; }
- (void)otherMouseDown:(NSEvent *)event { (void)event; }
- (void)scrollWheel:(NSEvent *)event { (void)event; }
#endif
@end

namespace nve::apple {

namespace {

void fill_root(NvePlatformView *view, NvePlatformView *root) {
  if (!CGRectEqualToRect(view.frame, root.bounds)) view.frame = root.bounds;
}

template <class View>
View *make_layer(NvePlatformView *root) {
  View *v = [[View alloc] initWithFrame:root.bounds];
#if TARGET_OS_OSX
  v.wantsLayer = YES;
  v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
#else
  v.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
#endif
  return v;
}

}  // namespace

void TopLayerHost::ensure(NvePlatformView *root) {
  if (root == nil) return;
  if (content == nil) content = make_layer<NveAppleContentContainerView>(root);
  if (overlay == nil) overlay = make_layer<NveAppleOverlayContainerView>(root);
  fill_root(content, root);
  fill_root(overlay, root);
  if (content.superview != root) [root addSubview:content];
  if (overlay.superview != root || root.subviews.lastObject != overlay) {
#if TARGET_OS_OSX
    [root addSubview:overlay positioned:NSWindowAbove relativeTo:nil];
#else
    [root addSubview:overlay];
    [root bringSubviewToFront:overlay];
#endif
  }
}

void TopLayerHost::set(const TopLayerPolicy &policy, std::span<NvePlatformView *const> views) {
  if (overlay == nil) return;
  const auto items = policy.overlays();
  const size_t modal = policy.topmost_modal_index();
  const bool modal_open = modal < items.size();
  const CGRect bounds = overlay.bounds;
  stack_.clear();
  size_t scrims = 0u;
  NSUInteger active_start = 0u;
  for (size_t i = 0u; i < items.size() && i < views.size(); ++i) {
    NvePlatformView *v = views[i];
    if (v == nil) continue;
    const NveOverlayItem &ov = items[i];
    if (i == modal) active_start = static_cast<NSUInteger>(stack_.size());
    if (nve::host::overlay_blocks_input(ov)) {
      if (scrims == scrims_.size()) scrims_.push_back([[NveAppleOverlayScrimView alloc] initWithFrame:bounds]);
      NveAppleOverlayScrimView *scrim = scrims_[scrims++];
      if (!CGRectEqualToRect(scrim.frame, bounds)) scrim.frame = bounds;
      const uint32_t rgba = nve::host::overlay_has_scrim(ov) ? ov.backdrop_color : 0u;
      if (scrim.nveScrimRgba != rgba) scrim.nveScrimRgba = rgba;
      stack_.push_back(scrim);
    }
    const CGRect frame = CGRectMake(ov.x, ov.y, ov.width, ov.height);
    if (!CGRectEqualToRect(v.frame, frame)) v.frame = frame;
#if !TARGET_OS_OSX
    v.accessibilityViewIsModal = i == modal ? YES : NO;
    v.accessibilityElementsHidden = policy.is_inert(i) ? YES : NO;
    v.userInteractionEnabled = policy.is_inert(i) ? NO : YES;
#endif
    stack_.push_back(v);
  }
  // Detach what is no longer mounted: closed overlays (alive in the tree) and spare scrims.
  NSArray<NvePlatformView *> *mounted = overlay.subviews;
  for (NSUInteger j = mounted.count; j-- > 0u;) {
    NvePlatformView *sv = mounted[j];
    if (std::find(stack_.begin(), stack_.end(), sv) == stack_.end()) [sv removeFromSuperview];
  }
  stack_views(overlay, stack_, [](NvePlatformView *) { return true; });
  overlay.nveActiveSubviewStart = modal_open ? active_start : 0u;
  if (content != nil) content.nveInert = modal_open ? YES : NO;
}

void TopLayerHost::clear() {
  if (overlay != nil) {
    NSArray<NvePlatformView *> *mounted = overlay.subviews;
    for (NSUInteger j = mounted.count; j-- > 0u;) [mounted[j] removeFromSuperview];
    overlay.nveActiveSubviewStart = 0u;
  }
  scrims_.clear();
  stack_.clear();
  if (content != nil) content.nveInert = NO;
}

}  // namespace nve::apple
