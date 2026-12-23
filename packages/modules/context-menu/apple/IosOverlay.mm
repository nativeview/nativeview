#import "Internal.hpp"

#if TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)

#include <algorithm>
#include <vector>

namespace nv::context_menu::apple {

MountedUiViewRecord capture_ui_view_record(uint32_t node_id, UIView *view) {
  MountedUiViewRecord rec{};
  rec.node_id = node_id;
  rec.view = view;
  rec.original_superview = view.superview;
  if (view.superview != nil) {
    const NSUInteger idx = [view.superview.subviews indexOfObjectIdenticalTo:view];
    rec.original_index = (idx == NSNotFound) ? view.superview.subviews.count : idx;
  }
  rec.original_frame = view.frame;
  rec.original_bounds = view.bounds;
  rec.original_center = view.center;
  rec.original_transform = view.transform;
  rec.original_alpha = view.alpha;
  rec.original_layer_opacity = view.layer.opacity;
  rec.original_hidden = view.hidden;
  rec.original_user_interaction = view.userInteractionEnabled;
  rec.original_autoresizing = view.autoresizingMask;
  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    rec.was_nv_container = YES;
    rec.original_nv_pointer_events_none = ((NvAppleContainerView *)view).nvPointerEventsNone;
  }
  return rec;
}

void restore_ui_view_record(const MountedUiViewRecord &rec) {
  UIView *v = rec.view;
  if (v == nil) return;
  UIView *expectedHost = rec.slot_view;
  UIView *origSuper = rec.original_superview;
  // Guard against zombie view resurrection: if the reconciler unmounted or recycled `v` while
  // hoisted, `v.superview` is no longer our host container — do not re-add or mutate it.
  if (expectedHost != nil) {
    if (v.superview != expectedHost) return;
  } else if (v.superview != origSuper) {
    return;
  }
  if (v.superview != origSuper) {
    [v removeFromSuperview];
    if (origSuper != nil) {
      const NSUInteger idx = std::min<NSUInteger>(rec.original_index, origSuper.subviews.count);
      [origSuper insertSubview:v atIndex:idx];
    }
  }
  v.autoresizingMask = rec.original_autoresizing;
  v.transform = CGAffineTransformIdentity;
  if (CGAffineTransformIsIdentity(rec.original_transform)) {
    v.frame = rec.original_frame;
  } else {
    v.bounds = rec.original_bounds;
    v.center = rec.original_center;
    v.transform = rec.original_transform;
  }
  v.alpha = rec.original_alpha;
  v.layer.opacity = rec.original_layer_opacity;
  v.hidden = rec.original_hidden;
  v.userInteractionEnabled = rec.original_user_interaction;
  if (rec.was_nv_container && [v isKindOfClass:[NvAppleContainerView class]]) {
    ((NvAppleContainerView *)v).nvPointerEventsNone = rec.original_nv_pointer_events_none;
  }
}

UIWindow *_Nullable resolve_uikit_overlay_window(UIView *_Nullable anchor) {
  if (anchor.window != nil) return anchor.window;
  for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
    if (scene.activationState != UISceneActivationStateForegroundActive) continue;
    if (![scene isKindOfClass:[UIWindowScene class]]) continue;
    UIWindowScene *ws = (UIWindowScene *)scene;
    for (UIWindow *w in ws.windows) {
      if (w.isKeyWindow && !w.hidden) return w;
    }
    if (ws.windows.firstObject != nil) return ws.windows.firstObject;
  }
  return nil;
}

static size_t count_visible_top_items(const std::vector<MenuItem> &items) {
  size_t count = 0u;
  for (const auto &it : items) {
    if (it.kind == kElementAction && it.is_hidden()) continue;
    if (it.kind == kElementSubmenu && it.is_display_inline()) {
      count += count_visible_top_items(it.children);
    } else if (it.kind != kElementSeparator) {
      ++count;
    }
  }
  return count;
}

static CGRect estimate_uikit_menu_rect(CGRect preview_rect, CGRect safe_bounds, size_t item_count) {
  const CGFloat minW = static_cast<CGFloat>(NV_CONTEXT_MENU_MIN_WIDTH_PX);
  const CGFloat maxW = static_cast<CGFloat>(NV_CONTEXT_MENU_MAX_WIDTH_PX);
  const CGFloat rowH = static_cast<CGFloat>(NV_CONTEXT_MENU_ITEM_HEIGHT_PX);
  const CGFloat menuW = std::clamp(std::max(preview_rect.size.width, minW), minW, maxW);
  const CGFloat menuH = std::clamp(static_cast<CGFloat>(std::max<size_t>(item_count, 1u)) * rowH + 16.0, 44.0, 320.0);
  CGFloat x = preview_rect.origin.x;
  CGFloat y = CGRectGetMaxY(preview_rect) + kPreviewMenuGap;
  if (safe_bounds.size.height > 0.0 && y + menuH > CGRectGetMaxY(safe_bounds)) {
    const CGFloat aboveY = preview_rect.origin.y - kPreviewMenuGap - menuH;
    if (aboveY >= CGRectGetMinY(safe_bounds)) y = aboveY;
  }
  return clamp_rect_to_bounds(CGRectMake(x, y, menuW, menuH), safe_bounds);
}

void layout_uikit_mounted_accessories(const std::vector<MountedUiViewRecord> &mounted,
                                      const MenuSpec &spec,
                                      UIWindow *_Nullable win,
                                      UIView *_Nullable anchor_view,
                                      UIViewController *_Nullable preview_vc) {
  if (mounted.empty() || win == nil) return;
  auto rectInOverlayWin = [&](UIView *v) -> CGRect {
    if (v == nil || v.window == nil || v.bounds.size.width <= 1.0 || v.bounds.size.height <= 1.0) {
      return CGRectZero;
    }
    const CGRect inVWin = [v convertRect:v.bounds toView:nil];
    return (v.window == win) ? inVWin : [win convertRect:inVWin fromWindow:v.window];
  };
  auto isVisiblePlatterRect = [&](CGRect r) -> bool {
    if (CGRectIsNull(r) || CGRectIsEmpty(r)) return false;
    if (!CGRectIntersectsRect(r, win.bounds)) return false;
    const bool fullScreen =
        r.size.width >= win.bounds.size.width - 1.0 && r.size.height >= win.bounds.size.height - 1.0;
    return !fullScreen;
  };

  CGRect previewRect = CGRectZero;
  UIView *previewPlatter = nil;
  UIView *pvView = preview_vc.viewIfLoaded;
  const CGSize expectedPvSize =
      (preview_vc != nil && preview_vc.preferredContentSize.width > 1.0 && preview_vc.preferredContentSize.height > 1.0)
          ? preview_vc.preferredContentSize
          : (pvView != nil ? pvView.bounds.size : CGSizeZero);

  // 1. Direct/ancestor match for OS versions that mount `preview_vc.view` on-screen inside the platter.
  for (UIView *cur = pvView; cur != nil && cur != win; cur = cur.superview) {
    const CGRect candidate = rectInOverlayWin(cur);
    const bool atUnpositionedOrigin =
        std::abs(candidate.origin.x) < 1.0 && std::abs(candidate.origin.y) < 1.0;
    if (isVisiblePlatterRect(candidate) &&
        (!atUnpositionedOrigin || anchor_view == nil || anchor_view.window == nil)) {
      previewRect = candidate;
      previewPlatter = cur;
      break;
    }
  }

  // 2. On iOS 16+/27+, UIKit stages `preview_vc.view` off-screen (`x = -windowWidth`) and portals
  // it into a lifted platter inside UIKit's context-menu sibling container in `win.subviews`.
  // Scan only non-app, non-overlay subviews of `win` (depth <= 4) without private APIs.
  if (CGRectIsEmpty(previewRect) && expectedPvSize.width > 1.0 && expectedPvSize.height > 1.0) {
    struct PlatterSearch {
      UIView *match = nil;
      CGRect rect = CGRectZero;
      CGFloat bestErr = 1e9;
    } search;
    auto visit = [&](auto &&self, UIView *v, int depth) -> void {
      if (v == nil || v.hidden || v.alpha <= 0.01 || depth > 4) return;
      const CGRect r = rectInOverlayWin(v);
      if (isVisiblePlatterRect(r)) {
        const CGFloat dw = std::abs(r.size.width - expectedPvSize.width);
        const CGFloat dh = std::abs(r.size.height - expectedPvSize.height);
        if (dw <= 6.0 && dh <= 6.0) {
          const CGFloat err = dw + dh;
          if (err < search.bestErr) {
            search.bestErr = err;
            search.match = v;
            search.rect = r;
          }
          return;
        }
      }
      for (UIView *child in v.subviews) {
        self(self, child, depth + 1);
      }
    };
    for (UIView *sub in win.subviews.reverseObjectEnumerator) {
      if ([sub isKindOfClass:[NvContextMenuPassthroughContainer class]]) continue;
      if (anchor_view != nil && [anchor_view isDescendantOfView:sub]) continue;
      visit(visit, sub, 0);
      if (search.match != nil) {
        previewPlatter = search.match;
        previewRect = search.rect;
        break;
      }
    }
  }

  if (CGRectIsEmpty(previewRect)) {
    if (anchor_view != nil && anchor_view.window != nil) {
      previewRect = rectInOverlayWin(anchor_view);
    } else {
      previewRect = CGRectMake(CGRectGetMidX(win.bounds) - 110.0, CGRectGetMidY(win.bounds) - 60.0, 220.0, 120.0);
    }
  }

  const CGRect safeArea = UIEdgeInsetsInsetRect(win.bounds, win.safeAreaInsets);
  const CGRect safeBounds = CGRectInset(safeArea, kAccessoryMargin, kAccessoryMargin);
  CGRect menuRect = CGRectZero;
  if (previewPlatter != nil && previewPlatter.superview != nil) {
    for (UIView *sib in previewPlatter.superview.subviews) {
      if (sib == previewPlatter || sib.hidden || sib.alpha <= 0.01) continue;
      const CGRect candidate = rectInOverlayWin(sib);
      if (isVisiblePlatterRect(candidate) && candidate.size.width >= 100.0 && candidate.size.height >= 40.0) {
        menuRect = candidate;
        break;
      }
    }
  }
  if (CGRectIsEmpty(menuRect)) {
    menuRect = estimate_uikit_menu_rect(previewRect, safeBounds, count_visible_top_items(spec.items));
  }
  const bool isRtl = (anchor_view != nil &&
                      anchor_view.effectiveUserInterfaceLayoutDirection == UIUserInterfaceLayoutDirectionRightToLeft);

  std::vector<MenuAccessory> activeSpecs;
  std::vector<CGSize> activeSizes;
  std::vector<UIView *> activeSlots;
  activeSpecs.reserve(mounted.size());
  activeSizes.reserve(mounted.size());
  activeSlots.reserve(mounted.size());
  for (const auto &rec : mounted) {
    UIView *slot = rec.slot_view;
    if (slot == nil) continue;
    const auto it = std::find_if(spec.accessories.begin(), spec.accessories.end(),
                                 [&](const MenuAccessory &a) { return a.node_id == rec.node_id; });
    activeSpecs.push_back(it != spec.accessories.end() ? *it : rec.accessory);
    UIView *v = rec.view;
    const CGSize sz = (v != nil && v.bounds.size.width > 0.0 && v.bounds.size.height > 0.0)
                          ? v.bounds.size
                          : rec.original_frame.size;
    activeSizes.push_back(sz);
    activeSlots.push_back(slot);
  }

  const std::vector<CGRect> frames =
      compute_accessory_frames(activeSpecs, activeSizes, previewRect, menuRect, true, safeBounds, isRtl);

  for (size_t i = 0u; i < activeSlots.size() && i < frames.size(); ++i) {
    UIView *slot = activeSlots[i];
    const CGAffineTransform prevTransform = slot.transform;
    slot.transform = CGAffineTransformIdentity;
    slot.frame = frames[i];
    slot.transform = prevTransform;
  }
}

}  // namespace nv::context_menu::apple

@implementation NvContextMenuPassthroughContainer

- (nullable UIView *)hitTest:(CGPoint)point withEvent:(nullable UIEvent *)event {
  UIView *hit = [super hitTest:point withEvent:event];
  return (hit == self) ? nil : hit;
}

- (void)layoutSubviews {
  [super layoutSubviews];
  if (self.onLayout != nil) self.onLayout();
}

@end

@implementation NvIOSContextMenuPreviewController

- (instancetype)initWithContentView:(UIView *)contentView
                      preferredSize:(CGSize)preferredSize
                       cornerRadius:(CGFloat)cornerRadius
                         onTeardown:(nullable void (^)(void))onTeardown {
  if ((self = [super initWithNibName:nil bundle:nil])) {
    _contentView = contentView;
    _cornerRadius = cornerRadius;
    _onTeardown = [onTeardown copy];
    if (preferredSize.width > 0.0 && preferredSize.height > 0.0) {
      self.preferredContentSize = preferredSize;
    } else if (contentView.bounds.size.width > 0.0 && contentView.bounds.size.height > 0.0) {
      self.preferredContentSize = contentView.bounds.size;
    }
  }
  return self;
}

- (void)dealloc {
  void (^cb)(void) = _onTeardown;
  _onTeardown = nil;
  if (cb != nil) {
    if (NSThread.isMainThread) cb();
    else dispatch_async(dispatch_get_main_queue(), cb);
  }
}

- (void)viewDidLoad {
  [super viewDidLoad];
  self.view.backgroundColor = [UIColor clearColor];
  if (self.cornerRadius >= 0.0) {
    self.view.layer.cornerRadius = self.cornerRadius;
    self.view.layer.masksToBounds = YES;
  }
  if (self.contentView != nil) {
    [self.contentView removeFromSuperview];
    self.contentView.transform = CGAffineTransformIdentity;
    self.contentView.frame = self.view.bounds;
    self.contentView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    [self.view addSubview:self.contentView];
    if (self.onHostViewLoaded != nil) self.onHostViewLoaded(self.view);
  }
}

- (void)viewDidLayoutSubviews {
  [super viewDidLayoutSubviews];
  if (self.contentView != nil && self.contentView.superview == self.view) {
    if (!CGRectEqualToRect(self.contentView.frame, self.view.bounds)) {
      self.contentView.frame = self.view.bounds;
    }
  }
  if (self.onLayout != nil) self.onLayout();
}

- (void)viewDidAppear:(BOOL)animated {
  [super viewDidAppear:animated];
  if (self.onLayout != nil) self.onLayout();
}

@end

#endif
