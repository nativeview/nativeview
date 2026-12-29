#import <nv/apple/top_layer.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/sheet_anim_core.h>
#import "NativePopover.h"

#include <algorithm>

using nv::host::TopLayerPolicy;

@implementation NvAppleContentContainerView
#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point {
  if (self.nvInert || self.hidden || self.superview == nil) return nil;
  const NSPoint local = [self convertPoint:point fromView:self.superview];
  NSView *outset = nil;
  if (NSView *exact = nv::apple::hit_test_subviews(self, local, &outset)) return exact;
  if (outset != nil) return outset;
  return NSPointInRect(local, self.bounds) ? self : nil;
}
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
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
  if (self.nvInert || !self.userInteractionEnabled || self.hidden) return nil;
  UIView *outset = nil;
  if (UIView *exact = nv::apple::hit_test_subviews(self, point, event, &outset)) return exact;
  if (outset != nil) return outset;
  return [self pointInside:point withEvent:event] ? self : nil;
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
- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  if (self.window != nil && self.nvOnWindowAttach != nil) self.nvOnWindowAttach();
}
#else
- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window != nil && self.nvOnWindowAttach != nil) self.nvOnWindowAttach();
}
#endif

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }

- (NSView *)hitTest:(NSPoint)point {
  if (self.hidden || self.superview == nil) return nil;
  const NSPoint local = [self convertPoint:point fromView:self.superview];
  NSView *outset = nil;
  if (NSView *exact = nv::apple::hit_test_subviews(self, local, &outset)) return exact;
  return outset;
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
  if (!self.userInteractionEnabled || self.hidden) return nil;
  UIView *outset = nil;
  if (UIView *exact = nv::apple::hit_test_subviews(self, point, event, &outset)) return exact;
  return outset;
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

constexpr int kPresentPendingAttempts = 20;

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

/// Presents the popovers `manager` could not present while the root had no window, a turn after
/// it joined one (the window finishes ordering in / the presenter finishes appearing), retrying a
/// few turns while one still waits.
void present_pending_after_window_attach(std::weak_ptr<NativePopoverManager> manager, int attempts) {
  constexpr int64_t kRetryNs = 50 * static_cast<int64_t>(NSEC_PER_MSEC);
  const int64_t delay = attempts == kPresentPendingAttempts ? 0 : kRetryNs;
  dispatch_after(dispatch_time(DISPATCH_TIME_NOW, delay), dispatch_get_main_queue(), ^{
    auto m = manager.lock();
    if (m && m->present_pending() && attempts > 1) present_pending_after_window_attach(manager, attempts - 1);
  });
}

}  // namespace

TopLayerHost::TopLayerHost() : native_popovers_(std::make_shared<NativePopoverManager>()) {}
TopLayerHost::~TopLayerHost() { clear(); }
TopLayerHost::TopLayerHost(TopLayerHost &&) noexcept = default;
TopLayerHost &TopLayerHost::operator=(TopLayerHost &&) noexcept = default;

void TopLayerHost::set_native_popover_callbacks(NativePopoverCallbacks callbacks) {
  if (native_popovers_) native_popovers_->set_callbacks(std::move(callbacks));
}

void TopLayerHost::ensure(NvPlatformView *root) {
  if (root == nil) return;
  root_ = root;
  if (content == nil) content = make_layer<NvAppleContentContainerView>(root);
  if (overlay == nil) {
    overlay = make_layer<NvAppleOverlayContainerView>(root);
    std::weak_ptr<NativePopoverManager> popovers = native_popovers_;
    overlay.nvOnWindowAttach = ^{ present_pending_after_window_attach(popovers, kPresentPendingAttempts); };
  }
  NvPlatformView *overlayHost = overlay.nvExternalHost ?: root;
  fill_root(content, root);
  fill_root(overlay, overlayHost);
  if (content.superview != root) [root addSubview:content];
  if (overlay.superview != overlayHost || overlayHost.subviews.lastObject != overlay) {
#if TARGET_OS_OSX
    [overlayHost addSubview:overlay positioned:NSWindowAbove relativeTo:nil];
#else
    [overlayHost addSubview:overlay];
    [overlayHost bringSubviewToFront:overlay];
#endif
  }
}

void TopLayerHost::set(const TopLayerPolicy &policy, std::span<NvPlatformView *const> views) {
  if (overlay == nil) return;
  const auto items = policy.overlays();
  const bool native_sheet_cap = nv_apple_docked_sheet_spi_available();
  size_t native_sheet_idx = items.size();
  size_t inline_modal_idx = items.size();
  for (size_t i = 0u; i < items.size() && i < views.size(); ++i) {
    if (views[i] == nil) continue;
    const NvOverlayItem &ov = items[i];
    if (ov.layer == NV_OVERLAY_LAYER_MODAL) {
      if (native_sheet_cap && nv::host::overlay_is_native(ov)) native_sheet_idx = i;
      else inline_modal_idx = i;
    }
  }
  const bool inline_modal_open = inline_modal_idx < items.size();
  const CGRect bounds = overlay.bounds;
  stack_.clear();
  native_ids_.clear();
  size_t scrims = 0u;
  NSUInteger active_start = 0u;
  NvPlatformView *root = root_;
  for (size_t i = 0u; i < items.size() && i < views.size(); ++i) {
    NvPlatformView *v = views[i];
    if (v == nil) continue;
    const NvOverlayItem &ov = items[i];
    if (ov.layer == NV_OVERLAY_LAYER_POPOVER && nv::host::overlay_is_native(ov) && native_popovers_) {
      native_ids_.push_back(ov.node_id);
      native_popovers_->open_or_update(ov, v, root);
      continue;
    }
    if (i == native_sheet_idx) {
      // Presented in a native UIKit modal sheet VC (`DockedSheetHost`): skip inline overlay/scrim.
      continue;
    }
    if (i == inline_modal_idx) active_start = static_cast<NSUInteger>(stack_.size());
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
    const bool item_inert = inline_modal_open && i < inline_modal_idx;
    v.accessibilityViewIsModal = i == inline_modal_idx ? YES : NO;
    v.accessibilityElementsHidden = item_inert ? YES : NO;
    v.userInteractionEnabled = item_inert ? NO : YES;
#endif
    stack_.push_back(v);
  }
  if (native_popovers_) native_popovers_->prune(native_ids_);
  // Detach what is no longer mounted: closed overlays (alive in the tree) and spare scrims.
  NSArray<NvPlatformView *> *mounted = overlay.subviews;
  for (NSUInteger j = mounted.count; j-- > 0u;) {
    NvPlatformView *sv = mounted[j];
    if (std::find(stack_.begin(), stack_.end(), sv) == stack_.end()) detach_view(sv);
  }
  stack_views(overlay, stack_, [](NvPlatformView *) { return true; });
  overlay.nvActiveSubviewStart = inline_modal_open ? active_start : 0u;
  if (content != nil) content.nvInert = inline_modal_open ? YES : NO;
}

void TopLayerHost::clear() {
  if (native_popovers_) native_popovers_->clear();
  if (overlay != nil) {
    overlay.nvExternalHost = nil;
    NSArray<NvPlatformView *> *mounted = overlay.subviews;
    for (NSUInteger j = mounted.count; j-- > 0u;) detach_view(mounted[j]);
    overlay.nvActiveSubviewStart = 0u;
  }
  scrims_.clear();
  stack_.clear();
  native_ids_.clear();
  if (content != nil) content.nvInert = NO;
}

void TopLayerHost::sync_popover_appearance() {
  if (native_popovers_) native_popovers_->sync_appearance();
}

bool TopLayerHost::has_native_popovers() const noexcept {
  return native_popovers_ && !native_popovers_->empty();
}

#if TARGET_OS_OSX
std::optional<NativePopoverHit> TopLayerHost::find_popover_for_window(NSWindow *window) const noexcept {
  return native_popovers_ ? native_popovers_->find_for_window(window) : std::nullopt;
}

bool TopLayerHost::contains_popover_window(NSWindow *window) const noexcept {
  return native_popovers_ && native_popovers_->contains_window(window);
}

bool TopLayerHost::is_view_in_popover(NSView *view) const noexcept {
  return native_popovers_ && native_popovers_->is_view_inside(view);
}

NSView *TopLayerHost::focused_popover_view() const noexcept {
  return native_popovers_ ? native_popovers_->focused_view() : nil;
}
#endif

bool TopLayerHost::should_suppress_anchor_click(uint32_t anchor_node_id, uint64_t now_us) {
  return native_popovers_ && native_popovers_->should_suppress_anchor_click(anchor_node_id, now_us);
}

}  // namespace nv::apple
