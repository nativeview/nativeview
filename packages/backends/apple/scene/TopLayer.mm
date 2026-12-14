#import <nv/apple/top_layer.h>

#include <algorithm>

using nv::host::TopLayerPolicy;

@implementation NvAppleContentContainerView
#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point { return self.nvInert ? nil : [super hitTest:point]; }
- (void)scrollWheel:(NSEvent *)event { if (!self.nvInert) [super scrollWheel:event]; }
- (BOOL)performKeyEquivalent:(NSEvent *)event { return self.nvInert ? NO : [super performKeyEquivalent:event]; }
- (BOOL)isAccessibilityElement { return NO; }
- (NSArray *)accessibilityChildren { return self.nvInert ? @[] : [super accessibilityChildren]; }
#else
- (void)setNvInert:(BOOL)nvInert {
  if (_nvInert == nvInert) return;
  _nvInert = nvInert;
  // Non-targetable and hidden from VoiceOver; controls keep their enabled look.
  self.userInteractionEnabled = !nvInert;
  self.accessibilityElementsHidden = nvInert;
  if (nvInert) [self endEditing:YES];
}
#endif
@end

@implementation NvAppleOverlayContainerView

- (BOOL)nvIsInActiveLayer:(NvPlatformView *)view {
  NvPlatformView *child = view;
  while (child != nil && child.superview != self) child = child.superview;
  if (child == nil) return NO;
  const NSUInteger i = [self.subviews indexOfObjectIdenticalTo:child];
  return i != NSNotFound && i >= self.nvActiveSubviewStart;
}

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }

- (NSView *)hitTest:(NSPoint)point {
  NSView *hit = [super hitTest:point];
  return hit == self ? nil : hit;
}

- (NSArray *)accessibilityChildren {
  NSArray *all = [super accessibilityChildren];
  if (self.nvActiveSubviewStart == 0u) return all;
  NSMutableArray *active = [NSMutableArray arrayWithCapacity:all.count];
  for (id child in all) {
    if (![child isKindOfClass:[NSView class]] || [self nvIsInActiveLayer:(NSView *)child]) [active addObject:child];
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

@implementation NvAppleOverlayScrimView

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

- (void)setNvScrimRgba:(uint32_t)rgba {
  _nvScrimRgba = rgba;
#if TARGET_OS_OSX
  self.layer.backgroundColor = rgba != 0u ? nv::apple::color_from_rgba(rgba).CGColor : NSColor.clearColor.CGColor;
#else
  self.backgroundColor = rgba != 0u ? nv::apple::color_from_rgba(rgba) : UIColor.clearColor;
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

namespace nv::apple {

namespace {

void fill_root(NvPlatformView *view, NvPlatformView *root) {
  if (!CGRectEqualToRect(view.frame, root.bounds)) view.frame = root.bounds;
}

template <class View>
View *make_layer(NvPlatformView *root) {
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

void TopLayerHost::ensure(NvPlatformView *root) {
  if (root == nil) return;
  if (content == nil) content = make_layer<NvAppleContentContainerView>(root);
  if (overlay == nil) overlay = make_layer<NvAppleOverlayContainerView>(root);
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

void TopLayerHost::set(const TopLayerPolicy &policy, std::span<NvPlatformView *const> views) {
  if (overlay == nil) return;
  const auto items = policy.overlays();
  const size_t modal = policy.topmost_modal_index();
  const bool modal_open = modal < items.size();
  const CGRect bounds = overlay.bounds;
  stack_.clear();
  size_t scrims = 0u;
  NSUInteger active_start = 0u;
  for (size_t i = 0u; i < items.size() && i < views.size(); ++i) {
    NvPlatformView *v = views[i];
    if (v == nil) continue;
    const NvOverlayItem &ov = items[i];
    if (i == modal) active_start = static_cast<NSUInteger>(stack_.size());
    if (nv::host::overlay_blocks_input(ov)) {
      if (scrims == scrims_.size()) scrims_.push_back([[NvAppleOverlayScrimView alloc] initWithFrame:bounds]);
      NvAppleOverlayScrimView *scrim = scrims_[scrims++];
      if (!CGRectEqualToRect(scrim.frame, bounds)) scrim.frame = bounds;
      const uint32_t rgba = nv::host::ScrimColor::of(ov).rgba();
      if (scrim.nvScrimRgba != rgba) scrim.nvScrimRgba = rgba;
      stack_.push_back(scrim);
    }
    const CGRect frame = CGRectMake(ov.x, ov.y, ov.width, ov.height);
    if (set_view_frame(v, frame)) {
      sync_clip_path_mask(v.layer, frame.size);
      sync_box_paint(v.layer, frame.size);
      sync_outline_layer_host(v.layer);
    }
#if !TARGET_OS_OSX
    v.accessibilityViewIsModal = i == modal ? YES : NO;
    v.accessibilityElementsHidden = policy.is_inert(i) ? YES : NO;
    v.userInteractionEnabled = policy.is_inert(i) ? NO : YES;
#endif
    stack_.push_back(v);
  }
  // Detach what is no longer mounted: closed overlays (alive in the tree) and spare scrims.
  NSArray<NvPlatformView *> *mounted = overlay.subviews;
  for (NSUInteger j = mounted.count; j-- > 0u;) {
    NvPlatformView *sv = mounted[j];
    if (std::find(stack_.begin(), stack_.end(), sv) == stack_.end()) detach_view(sv);
  }
  stack_views(overlay, stack_, [](NvPlatformView *) { return true; });
  overlay.nvActiveSubviewStart = modal_open ? active_start : 0u;
  if (content != nil) content.nvInert = modal_open ? YES : NO;
}

void TopLayerHost::clear() {
  if (overlay != nil) {
    NSArray<NvPlatformView *> *mounted = overlay.subviews;
    for (NSUInteger j = mounted.count; j-- > 0u;) detach_view(mounted[j]);
    overlay.nvActiveSubviewStart = 0u;
  }
  scrims_.clear();
  stack_.clear();
  if (content != nil) content.nvInert = NO;
}

}  // namespace nv::apple
