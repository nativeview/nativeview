#import "Internal.hpp"

#include <nv/context_menu/nv_context_menu_touch_policy.generated.h>

#if TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)

#include <algorithm>
#include <unordered_set>
#include <vector>

namespace nv::context_menu::apple {

UIColor *uikit_color_from_rgba(uint32_t rgba) {
  const UnpackedRgba u = unpack_rgba(rgba);
  return [UIColor colorWithRed:u.r green:u.g blue:u.b alpha:u.a];
}

UIImage *_Nullable build_uikit_menu_icon(const std::string &icon,
                                         std::optional<uint32_t> icon_color,
                                         MenuIconRenderingMode rendering) {
  if (icon.empty()) return nil;
  NSString *name = nv::host::apple::nsstring_from_utf8_or_empty(icon);
  UIColor *tint = icon_color.has_value() ? uikit_color_from_rgba(*icon_color) : nil;
  UIImageSymbolConfiguration *cfg = nil;
  if (@available(iOS 15.0, *)) {
    switch (rendering) {
      case MenuIconRenderingMode::Monochrome:
        if (@available(iOS 16.0, *)) {
          cfg = [UIImageSymbolConfiguration configurationPreferringMonochrome];
        }
        break;
      case MenuIconRenderingMode::Hierarchical:
        cfg = [UIImageSymbolConfiguration configurationWithHierarchicalColor:(tint ?: [UIColor labelColor])];
        break;
      case MenuIconRenderingMode::Multicolor:
        cfg = [UIImageSymbolConfiguration configurationPreferringMulticolor];
        break;
      case MenuIconRenderingMode::Automatic:
        break;
    }
  }
  UIImage *img = cfg != nil ? [UIImage systemImageNamed:name withConfiguration:cfg]
                            : [UIImage systemImageNamed:name];
  if (img == nil) return nil;
  if (tint != nil &&
      (rendering == MenuIconRenderingMode::Automatic || rendering == MenuIconRenderingMode::Monochrome)) {
    img = [img imageWithTintColor:tint renderingMode:UIImageRenderingModeAlwaysOriginal];
  }
  return img;
}

void apply_uikit_element_size(UIMenu *_Nullable menu, MenuElementSize size) {
  if (menu == nil || size == MenuElementSize::Default) return;
  if (@available(iOS 16.0, *)) {
    switch (size) {
      case MenuElementSize::Small: menu.preferredElementSize = UIMenuElementSizeSmall; break;
      case MenuElementSize::Medium: menu.preferredElementSize = UIMenuElementSizeMedium; break;
      case MenuElementSize::Large: menu.preferredElementSize = UIMenuElementSizeLarge; break;
      case MenuElementSize::Default: break;
    }
  }
}

CGAffineTransform uikit_accessory_hidden_transform(AccessoryTransition transition, size_t visual_edge) noexcept {
  switch (transition) {
    case AccessoryTransition::FadeScale:
      return CGAffineTransformMakeScale(0.92, 0.92);
    case AccessoryTransition::Slide: {
      const CGPoint off = accessory_slide_offset_top_down(visual_edge);
      return CGAffineTransformMakeTranslation(off.x, off.y);
    }
    case AccessoryTransition::None:
    case AccessoryTransition::Fade:
      return CGAffineTransformIdentity;
  }
  return CGAffineTransformIdentity;
}

void uikit_animate_accessories_in(const std::vector<MountedUiViewRecord> &mounted,
                                  id<UIContextMenuInteractionAnimating> _Nullable animator,
                                  BOOL (^isValid)(void),
                                  void (^ _Nullable relayout)(void)) {
  NSMutableArray<UIView *> *immediateSlots = [NSMutableArray array];
  for (const auto &rec : mounted) {
    UIView *slot = rec.slot_view;
    if (slot == nil) continue;
    const auto tr = rec.accessory.transition;
    const uint16_t delayMs = rec.accessory.transition_delay_ms;
    if (tr == AccessoryTransition::None && delayMs == 0u) {
      slot.alpha = 1.0;
      slot.transform = CGAffineTransformIdentity;
    } else if (delayMs > 0u) {
      slot.alpha = 0.0;
      slot.transform = uikit_accessory_hidden_transform(tr, rec.resolved_visual_edge);
      __weak UIView *weakSlot = slot;
      const NSTimeInterval delaySec = static_cast<NSTimeInterval>(delayMs) / 1000.0;
      if (tr == AccessoryTransition::None) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, static_cast<int64_t>(delaySec * NSEC_PER_SEC)),
                       dispatch_get_main_queue(), ^{
                         UIView *v = weakSlot;
                         if (!isValid() || v == nil) return;
                         v.alpha = 1.0;
                         v.transform = CGAffineTransformIdentity;
                       });
      } else {
        [UIView animateWithDuration:0.24
                              delay:delaySec
             usingSpringWithDamping:0.86
              initialSpringVelocity:0.0
                            options:(UIViewAnimationOptionBeginFromCurrentState |
                                     UIViewAnimationOptionAllowUserInteraction)
                         animations:^{
                           UIView *v = weakSlot;
                           if (!isValid() || v == nil) return;
                           v.alpha = 1.0;
                           v.transform = CGAffineTransformIdentity;
                         }
                         completion:nil];
      }
    } else if (animator != nil) {
      slot.alpha = 0.0;
      slot.transform = uikit_accessory_hidden_transform(tr, rec.resolved_visual_edge);
      [immediateSlots addObject:slot];
    } else {
      slot.alpha = 1.0;
      slot.transform = CGAffineTransformIdentity;
    }
  }
  if (animator != nil && immediateSlots.count > 0u) {
    [animator addAnimations:^{
      if (!isValid()) return;
      if (relayout != nil) relayout();
      for (UIView *slot in immediateSlots) {
        slot.alpha = 1.0;
        slot.transform = CGAffineTransformIdentity;
      }
    }];
  }
}

void uikit_animate_accessories_out(const std::vector<MountedUiViewRecord> &mounted,
                                   id<UIContextMenuInteractionAnimating> _Nullable animator,
                                   BOOL (^isValid)(void)) {
  if (animator == nil) return;
  NSMutableArray<UIView *> *animatedSlots = [NSMutableArray array];
  std::vector<CGAffineTransform> targetTransforms;
  for (const auto &rec : mounted) {
    UIView *slot = rec.slot_view;
    if (slot == nil) continue;
    if (rec.accessory.transition == AccessoryTransition::None) {
      slot.alpha = 0.0;
    } else {
      [animatedSlots addObject:slot];
      targetTransforms.push_back(uikit_accessory_hidden_transform(rec.accessory.transition, rec.resolved_visual_edge));
    }
  }
  if (animatedSlots.count == 0u) return;
  [animator addAnimations:^{
    if (!isValid()) return;
    for (NSUInteger i = 0u; i < animatedSlots.count && i < targetTransforms.size(); ++i) {
      UIView *slot = animatedSlots[i];
      slot.alpha = 0.0;
      slot.transform = targetTransforms[i];
    }
  }];
}

CGSize uikit_resolve_preview_preferred_size(const PreviewConfig &pv, UIView *src, UIView *_Nullable anchor) {
  CGFloat w = pv.width > 0.0f ? static_cast<CGFloat>(pv.width) : src.bounds.size.width;
  CGFloat h = pv.height > 0.0f ? static_cast<CGFloat>(pv.height) : src.bounds.size.height;
  if (pv.size_mode == PreviewSize::Stretch && pv.width <= 0.0f) {
    if (UIWindow *win = resolve_uikit_overlay_window(anchor)) {
      const CGRect safeArea = UIEdgeInsetsInsetRect(win.bounds, win.safeAreaInsets);
      const CGFloat stretchW = CGRectGetWidth(safeArea) - 2.0 * kAccessoryMargin;
      if (stretchW > 0.0) w = stretchW;
    }
  }
  return CGSizeMake(w, h);
}

UITargetedPreview *_Nullable uikit_make_targeted_preview(const MenuSpec &spec, UIView *_Nullable target_view) {
  if (!spec.preview.has_value()) return nil;
  const auto &pv = *spec.preview;
  if (pv.target_node_id == 0u && pv.border_radius < 0.0f && !pv.background_color.has_value()) return nil;
  if (target_view == nil || target_view.window == nil) return nil;
  UIPreviewParameters *params = [[UIPreviewParameters alloc] init];
  if (pv.border_radius >= 0.0f) {
    params.visiblePath = [UIBezierPath bezierPathWithRoundedRect:target_view.bounds cornerRadius:pv.border_radius];
  }
  if (pv.background_color.has_value()) {
    params.backgroundColor = uikit_color_from_rgba(*pv.background_color);
  } else if (pv.border_radius >= 0.0f) {
    params.backgroundColor = [UIColor clearColor];
  }
  return [[UITargetedPreview alloc] initWithView:target_view parameters:params];
}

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

void uikit_mount_accessory_slots(const MenuSpec &spec,
                                 NvAppleComponentHost *host,
                                 UIView *_Nullable interaction_view,
                                 uint32_t preview_node_id,
                                 UIView *overlay,
                                 std::vector<MountedUiViewRecord> &mounted_out) {
  std::unordered_set<uint32_t> seenNodes;
  if (preview_node_id != 0u) seenNodes.insert(preview_node_id);

  for (const auto &acc : spec.accessories) {
    if (acc.node_id == 0u || !seenNodes.insert(acc.node_id).second) continue;
    UIView *src = [host nativeViewForNodeId:acc.node_id];
    if (src == nil || src == interaction_view ||
        (interaction_view != nil && [interaction_view isDescendantOfView:src])) {
      continue;
    }
    MountedUiViewRecord rec = capture_ui_view_record(acc.node_id, src);
    rec.accessory = acc;
    [host setNodeId:acc.node_id externallyHosted:YES];
    const CGSize sz = sanitize_accessory_size(rec.original_frame.size);
    UIView *slot = [[UIView alloc] initWithFrame:CGRectMake(0.0, 0.0, sz.width, sz.height)];
    slot.backgroundColor = [UIColor clearColor];
    slot.opaque = NO;
    slot.clipsToBounds = NO;
    slot.userInteractionEnabled = acc.interactive ? YES : NO;

    [src removeFromSuperview];
    src.transform = CGAffineTransformIdentity;
    src.frame = slot.bounds;
    src.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    src.alpha = 1.0;
    src.layer.opacity = 1.0f;
    src.hidden = NO;
    src.userInteractionEnabled = acc.interactive ? YES : NO;
    if ([src isKindOfClass:[NvAppleContainerView class]]) {
      ((NvAppleContainerView *)src).nvPointerEventsNone = acc.interactive ? NO : YES;
    }
    [slot addSubview:src];
    [overlay addSubview:slot];
    rec.slot_view = slot;
    mounted_out.push_back(rec);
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
  const CGFloat minH = static_cast<CGFloat>(NV_CONTEXT_MENU_TOUCH_ITEM_HEIGHT_PX);
  const CGFloat menuW = std::clamp(std::max(preview_rect.size.width, minW), minW, maxW);
  const CGFloat menuH = std::clamp(static_cast<CGFloat>(std::max<size_t>(item_count, 1u)) * rowH + 16.0, minH, 320.0);
  CGFloat x = preview_rect.origin.x;
  CGFloat y = CGRectGetMaxY(preview_rect) + kPreviewMenuGap;
  if (safe_bounds.size.height > 0.0 && y + menuH > CGRectGetMaxY(safe_bounds)) {
    const CGFloat aboveY = preview_rect.origin.y - kPreviewMenuGap - menuH;
    if (aboveY >= CGRectGetMinY(safe_bounds)) y = aboveY;
  }
  return clamp_rect_to_bounds(CGRectMake(x, y, menuW, menuH), safe_bounds);
}

void layout_uikit_mounted_accessories(std::vector<MountedUiViewRecord> &mounted,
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
  std::vector<size_t> activeIndices;
  activeSpecs.reserve(mounted.size());
  activeSizes.reserve(mounted.size());
  activeIndices.reserve(mounted.size());
  for (size_t idx = 0u; idx < mounted.size(); ++idx) {
    auto &rec = mounted[idx];
    if (rec.slot_view == nil) continue;
    const auto it = std::find_if(spec.accessories.begin(), spec.accessories.end(),
                                 [&](const MenuAccessory &a) { return a.node_id == rec.node_id; });
    const MenuAccessory effAcc = (it != spec.accessories.end()) ? *it : rec.accessory;
    rec.accessory = effAcc;
    activeSpecs.push_back(effAcc);
    UIView *v = rec.view;
    const bool isStretched = (effAcc.alignment == AccessoryAlignment::StretchTarget ||
                              effAcc.alignment == AccessoryAlignment::StretchScreen);
    const CGSize sz = (!isStretched && v != nil && v.bounds.size.width > 0.0 && v.bounds.size.height > 0.0)
                          ? v.bounds.size
                          : rec.original_frame.size;
    activeSizes.push_back(sz);
    activeIndices.push_back(idx);
  }

  std::vector<size_t> visualEdges;
  const std::vector<CGRect> frames =
      compute_accessory_frames(activeSpecs, activeSizes, previewRect, menuRect, true, safeBounds, isRtl, &visualEdges);

  for (size_t i = 0u; i < activeIndices.size() && i < frames.size(); ++i) {
    auto &rec = mounted[activeIndices[i]];
    if (i < visualEdges.size()) rec.resolved_visual_edge = visualEdges[i];
    UIView *slot = rec.slot_view;
    if (slot == nil) continue;
    const CGAffineTransform prevTransform = slot.transform;
    const BOOL hadTransform = !CGAffineTransformIsIdentity(prevTransform);
    if (hadTransform) slot.transform = CGAffineTransformIdentity;
    slot.frame = frames[i];
    if (UIView *v = rec.view;
        v != nil && v.superview == slot && CGAffineTransformIsIdentity(v.transform) &&
        !CGRectEqualToRect(v.frame, slot.bounds)) {
      v.frame = slot.bounds;
    }
    if (hadTransform) slot.transform = prevTransform;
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
                    backgroundColor:(nullable UIColor *)backgroundColor
                           sizeMode:(nv::context_menu::PreviewSize)sizeMode
                         onTeardown:(nullable void (^)(void))onTeardown {
  if ((self = [super initWithNibName:nil bundle:nil])) {
    _contentView = contentView;
    _cornerRadius = cornerRadius;
    _previewBackgroundColor = backgroundColor;
    _sizeMode = sizeMode;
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
  self.view.backgroundColor = self.previewBackgroundColor ?: [UIColor clearColor];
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
  if (self.sizeMode == nv::context_menu::PreviewSize::Stretch && self.preferredContentSize.width <= 0.0) {
    if (UIWindow *win = self.view.window) {
      const CGRect safeArea = UIEdgeInsetsInsetRect(win.bounds, win.safeAreaInsets);
      const CGFloat stretchW = CGRectGetWidth(safeArea) - 2.0 * nv::context_menu::apple::kAccessoryMargin;
      if (stretchW > 0.0) {
        const CGFloat h = self.preferredContentSize.height > 0.0 ? self.preferredContentSize.height
                                                                 : self.view.bounds.size.height;
        self.preferredContentSize = CGSizeMake(stretchW, h);
      }
    }
  }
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
