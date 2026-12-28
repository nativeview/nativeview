#pragma once

#import <CoreGraphics/CoreGraphics.h>
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/touch_scrubber.h>

#include <nv/context_menu/state.hpp>
#include <nv/host/platform/apple_objc.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <span>
#include <string_view>
#include <vector>

NS_ASSUME_NONNULL_BEGIN

namespace nv::context_menu::apple {

inline constexpr CGFloat kAccessoryStackGap = 8.0;
inline constexpr CGFloat kAccessoryMargin = 8.0;
inline constexpr CGFloat kSlideOffsetPx = 12.0;
inline constexpr CGFloat kDefaultAccessoryWidth = 220.0;
inline constexpr CGFloat kDefaultAccessoryHeight = 44.0;
inline constexpr CGFloat kLiftedMenuGap = 10.0;

inline constexpr size_t kVisualTop = 0u;
inline constexpr size_t kVisualBottom = 1u;
inline constexpr size_t kVisualLeft = 2u;
inline constexpr size_t kVisualRight = 3u;

struct UnpackedRgba {
  CGFloat r = 0.0;
  CGFloat g = 0.0;
  CGFloat b = 0.0;
  CGFloat a = 1.0;
};

/// Tracks `dismiss_revision` changes; returns `true` when an active menu should be dismissed.
inline bool should_dismiss_for_revision(BOOL& has_revision, uint32_t& last_revision,
                                        uint32_t revision) noexcept {
  if (!has_revision) {
    has_revision = YES;
    last_revision = revision;
    return false;
  }
  if (revision == last_revision) return false;
  last_revision = revision;
  return true;
}

/// Unpacks engine `Rgba` (`r | g << 8 | b << 16 | a << 24`) into normalized `[0, 1]` channels.
inline constexpr UnpackedRgba unpack_rgba(uint32_t c) noexcept {
  return UnpackedRgba{
      static_cast<CGFloat>(c & 0xFFu) / 255.0,
      static_cast<CGFloat>((c >> 8u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((c >> 16u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((c >> 24u) & 0xFFu) / 255.0,
  };
}

/// Resolves logical `AccessoryEdge` into visual edge (`0=Top`, `1=Bottom`, `2=Left`, `3=Right`).
inline size_t resolve_accessory_visual_edge(AccessoryEdge edge, CGRect target, CGRect safe_bounds,
                                            bool is_rtl) noexcept {
  const bool has_safe = (safe_bounds.size.width > 0.0 && safe_bounds.size.height > 0.0);
  switch (edge) {
    case AccessoryEdge::Top: return kVisualTop;
    case AccessoryEdge::Bottom: return kVisualBottom;
    case AccessoryEdge::Leading: return is_rtl ? kVisualRight : kVisualLeft;
    case AccessoryEdge::Trailing: return is_rtl ? kVisualLeft : kVisualRight;
    case AccessoryEdge::Auto: {
      if (has_safe) {
        const CGFloat above = target.origin.y - CGRectGetMinY(safe_bounds);
        const CGFloat below = CGRectGetMaxY(safe_bounds) - CGRectGetMaxY(target);
        return (below > above) ? kVisualBottom : kVisualTop;
      }
      return kVisualTop;
    }
  }
  return kVisualTop;
}

/// Top-down `(dx, dy)` offset from resting position toward the anchor edge for `Slide` transitions.
inline constexpr CGPoint accessory_slide_offset_top_down(size_t visual_edge) noexcept {
  switch (visual_edge) {
    case kVisualTop: return CGPointMake(0.0, kSlideOffsetPx);     // Top: slide up from anchor edge
    case kVisualBottom: return CGPointMake(0.0, -kSlideOffsetPx); // Bottom: slide down from anchor edge
    case kVisualLeft: return CGPointMake(kSlideOffsetPx, 0.0);    // Left: slide left from anchor edge
    case kVisualRight: return CGPointMake(-kSlideOffsetPx, 0.0);  // Right: slide right from anchor edge
    default: return CGPointZero;
  }
}

inline bool decode_nsdata_spec(NSData *_Nullable data, MenuSpec &out) {
  if (data == nil || data.length == 0u) {
    out = MenuSpec{};
    return false;
  }
  const auto *ptr = static_cast<const uint8_t *>(data.bytes);
  return decode_spec(std::span<const uint8_t>(ptr, data.length), out);
}

inline bool decode_nsdata_deferred(NSData *_Nullable data, DeferredPayload &out) {
  if (data == nil || data.length == 0u) {
    out = DeferredPayload{};
    return false;
  }
  const auto *ptr = static_cast<const uint8_t *>(data.bytes);
  return decode_deferred(std::span<const uint8_t>(ptr, data.length), out);
}

/// Dispatches a `nv.context_menu` table event for `node_id`, carrying `word0` when `has_word`.
inline void dispatch_event(NvAppleComponentHost *_Nullable host, uint32_t node_id, uint32_t event_id, uint32_t word0,
                           bool has_word) {
  if (host == nil || node_id == 0u) return;
  [host dispatchTableEvent:event_id
                  forTable:NV_TABLE_CONTEXT_MENU_KEY
                    nodeId:node_id
                     flags:0u
                   payload:(has_word ? &word0 : nullptr)
              payloadCount:(has_word ? 1u : 0u)
                     bytes:nil];
}

inline CGSize sanitize_accessory_size(CGSize raw) noexcept {
  const CGFloat w = (std::isfinite(raw.width) && raw.width > 0.0) ? raw.width : kDefaultAccessoryWidth;
  const CGFloat h = (std::isfinite(raw.height) && raw.height > 0.0) ? raw.height : kDefaultAccessoryHeight;
  return CGSizeMake(w, h);
}

inline std::pair<CGFloat, CGFloat> align_accessory_axis(CGFloat target_start, CGFloat target_len, CGFloat item_len,
                                                        CGFloat offset, AccessoryAlignment align, bool flip_rtl,
                                                        bool has_safe, CGFloat safe_start, CGFloat safe_len) noexcept {
  if (align == AccessoryAlignment::StretchTarget) {
    const CGFloat len = (target_len > 0.0) ? target_len : item_len;
    return {target_start + offset, len};
  }
  if (align == AccessoryAlignment::StretchScreen) {
    if (has_safe && safe_len > 0.0) {
      return {safe_start + offset, safe_len};
    }
    const CGFloat len = (target_len > 0.0) ? target_len : item_len;
    return {target_start + offset, len};
  }
  AccessoryAlignment eff = align;
  if (flip_rtl) {
    if (align == AccessoryAlignment::Start) eff = AccessoryAlignment::End;
    else if (align == AccessoryAlignment::End) eff = AccessoryAlignment::Start;
  }
  switch (eff) {
    case AccessoryAlignment::Start: return {target_start + offset, item_len};
    case AccessoryAlignment::Center: return {target_start + (target_len - item_len) * 0.5 + offset, item_len};
    case AccessoryAlignment::End: return {target_start + target_len - item_len + offset, item_len};
    case AccessoryAlignment::StretchTarget:
    case AccessoryAlignment::StretchScreen:
      return {target_start + offset, item_len};
  }
  return {target_start + offset, item_len};
}

inline CGRect clamp_rect_to_bounds(CGRect r, CGRect bounds) noexcept {
  if (bounds.size.width <= 0.0 || bounds.size.height <= 0.0) return r;
  const CGFloat minX = CGRectGetMinX(bounds);
  const CGFloat maxX = CGRectGetMaxX(bounds) - r.size.width;
  const CGFloat minY = CGRectGetMinY(bounds);
  const CGFloat maxY = CGRectGetMaxY(bounds) - r.size.height;
  r.origin.x = (maxX >= minX) ? std::clamp(r.origin.x, minX, maxX) : minX;
  r.origin.y = (maxY >= minY) ? std::clamp(r.origin.y, minY, maxY) : minY;
  return r;
}

/// Computes non-overlapping, safe-area-clamped top-down frames for each `MenuAccessory`.
inline std::vector<CGRect> compute_accessory_frames(std::span<const MenuAccessory> accessories,
                                                    std::span<const CGSize> sizes,
                                                    CGRect preview_rect,
                                                    CGRect menu_rect,
                                                    bool has_preview,
                                                    CGRect safe_bounds,
                                                    bool is_rtl,
                                                    std::vector<size_t> *_Nullable out_visual_edges = nullptr) {
  std::vector<CGRect> out;
  out.reserve(accessories.size());
  if (out_visual_edges != nullptr) {
    out_visual_edges->clear();
    out_visual_edges->reserve(accessories.size());
  }
  std::array<CGFloat, 8u> edge_stacks{};

  for (size_t i = 0u; i < accessories.size(); ++i) {
    const MenuAccessory &acc = accessories[i];
    const CGSize sz = sanitize_accessory_size(i < sizes.size() ? sizes[i] : CGSizeZero);
    const CGFloat ox = std::isfinite(acc.offset_x) ? static_cast<CGFloat>(acc.offset_x) : 0.0;
    const CGFloat oy = std::isfinite(acc.offset_y) ? static_cast<CGFloat>(acc.offset_y) : 0.0;
    const bool use_preview = (acc.location == AccessoryLocation::Preview && has_preview);
    const CGRect target = use_preview ? preview_rect : menu_rect;

    const bool has_safe = (safe_bounds.size.width > 0.0 && safe_bounds.size.height > 0.0);
    const size_t visual_edge = resolve_accessory_visual_edge(acc.edge, target, safe_bounds, is_rtl);
    if (out_visual_edges != nullptr) out_visual_edges->push_back(visual_edge);
    const size_t slot = (use_preview ? 0u : 4u) + visual_edge;
    const CGFloat stack_off = edge_stacks[slot];

    CGRect r = CGRectZero;
    if (visual_edge == 0u) {  // Top
      auto [x, w] = align_accessory_axis(target.origin.x, target.size.width, sz.width, ox, acc.alignment, is_rtl,
                                         has_safe, CGRectGetMinX(safe_bounds), safe_bounds.size.width);
      const CGFloat y = target.origin.y - sz.height + oy - stack_off;
      r = CGRectMake(x, y, w, sz.height);
      edge_stacks[slot] += sz.height + kAccessoryStackGap;
    } else if (visual_edge == 1u) {  // Bottom
      auto [x, w] = align_accessory_axis(target.origin.x, target.size.width, sz.width, ox, acc.alignment, is_rtl,
                                         has_safe, CGRectGetMinX(safe_bounds), safe_bounds.size.width);
      const CGFloat y = CGRectGetMaxY(target) + oy + stack_off;
      r = CGRectMake(x, y, w, sz.height);
      edge_stacks[slot] += sz.height + kAccessoryStackGap;
    } else if (visual_edge == 2u) {  // Left
      const CGFloat eff_ox = is_rtl ? -ox : ox;
      const CGFloat x = target.origin.x - sz.width + eff_ox - stack_off;
      auto [y, h] = align_accessory_axis(target.origin.y, target.size.height, sz.height, oy, acc.alignment, false,
                                         has_safe, CGRectGetMinY(safe_bounds), safe_bounds.size.height);
      r = CGRectMake(x, y, sz.width, h);
      edge_stacks[slot] += sz.width + kAccessoryStackGap;
    } else {  // Right
      const CGFloat eff_ox = is_rtl ? -ox : ox;
      const CGFloat x = CGRectGetMaxX(target) + eff_ox + stack_off;
      auto [y, h] = align_accessory_axis(target.origin.y, target.size.height, sz.height, oy, acc.alignment, false,
                                         has_safe, CGRectGetMinY(safe_bounds), safe_bounds.size.height);
      r = CGRectMake(x, y, sz.width, h);
      edge_stacks[slot] += sz.width + kAccessoryStackGap;
    }

    r = clamp_rect_to_bounds(r, safe_bounds);

    // If safe-area clamping pushed this accessory onto an already-placed sibling, nudge it along
    // the edge stacking axis, preferring the outward direction away from `preview_rect`/`menu_rect`.
    const bool vertical_edge = (visual_edge == 0u || visual_edge == 1u);
    auto fits_safe = [&](CGRect cand) noexcept {
      if (safe_bounds.size.width <= 0.0 || safe_bounds.size.height <= 0.0) return true;
      return CGRectGetMinX(cand) >= CGRectGetMinX(safe_bounds) - 0.5 &&
             CGRectGetMaxX(cand) <= CGRectGetMaxX(safe_bounds) + 0.5 &&
             CGRectGetMinY(cand) >= CGRectGetMinY(safe_bounds) - 0.5 &&
             CGRectGetMaxY(cand) <= CGRectGetMaxY(safe_bounds) + 0.5;
    };
    auto hits_anchor = [&](CGRect cand) noexcept {
      if (has_preview && !CGRectIsEmpty(preview_rect) && CGRectIntersectsRect(cand, preview_rect)) return true;
      if (!CGRectIsEmpty(menu_rect) && CGRectIntersectsRect(cand, menu_rect)) return true;
      return false;
    };
    for (size_t pass = 0u; pass < out.size(); ++pass) {
      bool shifted = false;
      for (const CGRect &prev : out) {
        if (!CGRectIntersectsRect(r, prev)) continue;
        CGRect first = r;
        CGRect second = r;
        if (vertical_edge) {
          const CGFloat aboveY = CGRectGetMinY(prev) - kAccessoryStackGap - r.size.height;
          const CGFloat belowY = CGRectGetMaxY(prev) + kAccessoryStackGap;
          if (visual_edge == 0u) {  // Top: try upward first to avoid pushing onto preview/menu
            first.origin.y = aboveY;
            second.origin.y = belowY;
          } else {  // Bottom: try downward first
            first.origin.y = belowY;
            second.origin.y = aboveY;
          }
        } else {
          const CGFloat leftX = CGRectGetMinX(prev) - kAccessoryStackGap - r.size.width;
          const CGFloat rightX = CGRectGetMaxX(prev) + kAccessoryStackGap;
          if (visual_edge == 2u) {  // Left: try leftward first
            first.origin.x = leftX;
            second.origin.x = rightX;
          } else {  // Right: try rightward first
            first.origin.x = rightX;
            second.origin.x = leftX;
          }
        }
        const bool firstFits = fits_safe(first);
        const bool secondFits = fits_safe(second);
        if (firstFits && !hits_anchor(first)) {
          r = first;
          shifted = true;
        } else if (secondFits && !hits_anchor(second)) {
          r = second;
          shifted = true;
        } else if (firstFits) {
          r = first;
          shifted = true;
        } else if (secondFits) {
          r = second;
          shifted = true;
        }
        r = clamp_rect_to_bounds(r, safe_bounds);
      }
      if (!shifted) break;
    }
    out.push_back(r);
  }
  return out;
}

}  // namespace nv::context_menu::apple

#if TARGET_OS_OSX

/// Scrubs with the mouse button that opened an `NSMenu` and is still held. AppKit's menu tracking
/// loop swallows the mouse events, so the button and the cursor are sampled from its run-loop mode.
/// `NSMenu` highlights and activates its own rows; only accessories are targets here.
@interface NvMacMenuScrubber : NSObject
- (void)beginWithHost:(nullable NvAppleComponentHost *)host
    nodeAtScreenPoint:(uint32_t (^)(NSPoint))nodeAtScreenPoint
    driveControlAtScreenPoint:(BOOL (^ _Nullable)(NSPoint, NvInteractionEvent))driveControlAtScreenPoint;
/// The menu closed on its own: activates the target when that was the release of the button.
- (void)menuClosed;
/// Ends the scrub without activation.
- (void)cancel;
@end

@interface NvMacContextMenuTarget : NSObject <NSMenuDelegate> {
 @public
  nv::context_menu::MenuSpec spec_;
  nv::context_menu::DeferredPayload deferred_;
}
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, weak, nullable) NSView *anchorView;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, strong, nullable) NSMenu *activeMenu;
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NSMutableArray<NSMenuItem *> *> *deferredPlaceholders;
@property (nonatomic, assign) NSPoint lastClickScreenPoint;
@property (nonatomic, assign) BOOL hasLastClickScreenPoint;
@property (nonatomic, readonly) NSUInteger mountedAccessoryPanelCount;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
- (void)syncDismissRevision:(uint32_t)revision;
- (void)dismissActiveMenu;
- (nullable NSMenu *)buildContextMenu;
- (void)applyDeferredResolutionsLive;
- (void)syncMountedAccessoryBounds;
@end

@interface NvMacContextMenuContainerView : NvAppleContainerView
@property (nonatomic, weak, nullable) NvMacContextMenuTarget *nvContextMenuTarget;
@end

#elif TARGET_OS_TV

@interface NvTvContextMenuTarget : NSObject {
 @public
  nv::context_menu::MenuSpec spec_;
  nv::context_menu::DeferredPayload deferred_;
}
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, weak, nullable) UIView *anchorView;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
- (void)syncDismissRevision:(uint32_t)revision;
- (void)dismissActiveMenu;
- (void)handleLongPress:(UILongPressGestureRecognizer *)recognizer;
- (void)resolvePendingDeferredElements;
@end

#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)

typedef void (^NvDeferredCompletion)(NSArray<UIMenuElement *> *elements);

namespace nv::context_menu::apple {

struct MountedUiViewRecord {
  uint32_t node_id = 0u;
  MenuAccessory accessory{};
  size_t resolved_visual_edge = 0u;
  __weak UIView *_Nullable view = nil;
  __weak UIView *_Nullable original_superview = nil;
  __weak UIView *_Nullable slot_view = nil;
  NSUInteger original_index = 0u;
  CGRect original_frame = CGRectZero;
  CGRect original_bounds = CGRectZero;
  CGPoint original_center = CGPointZero;
  CGAffineTransform original_transform = CGAffineTransformIdentity;
  CGFloat original_alpha = 1.0;
  float original_layer_opacity = 1.0f;
  BOOL original_hidden = NO;
  BOOL original_user_interaction = YES;
  BOOL original_nv_pointer_events_none = NO;
  BOOL was_nv_container = NO;
  UIViewAutoresizing original_autoresizing = UIViewAutoresizingNone;
};

UIColor *uikit_color_from_rgba(uint32_t rgba);
UIImage *_Nullable build_uikit_menu_icon(const std::string &icon,
                                         std::optional<uint32_t> icon_color,
                                         MenuIconRenderingMode rendering);
void apply_uikit_element_size(UIMenu *_Nullable menu, MenuElementSize size);
CGAffineTransform uikit_accessory_hidden_transform(AccessoryTransition transition, size_t visual_edge) noexcept;
void uikit_animate_accessories_in(const std::vector<MountedUiViewRecord> &mounted,
                                  id<UIContextMenuInteractionAnimating> _Nullable animator,
                                  BOOL (^isValid)(void),
                                  void (^ _Nullable relayout)(void));
CGSize uikit_resolve_preview_preferred_size(const PreviewConfig &pv, UIView *src, UIView *_Nullable anchor);
UITargetedPreview *_Nullable uikit_make_targeted_preview(const MenuSpec &spec, UIView *_Nullable target_view);

MountedUiViewRecord capture_ui_view_record(uint32_t node_id, UIView *view);
void restore_ui_view_record(const MountedUiViewRecord &rec);
void uikit_mount_accessory_slots(const MenuSpec &spec,
                                 NvAppleComponentHost *host,
                                 UIView *_Nullable interaction_view,
                                 uint32_t preview_node_id,
                                 UIView *overlay,
                                 std::vector<MountedUiViewRecord> &mounted_out);
UIWindow *_Nullable resolve_uikit_overlay_window(UIView *_Nullable anchor);
void layout_uikit_mounted_accessories(std::vector<MountedUiViewRecord> &mounted,
                                      const MenuSpec &spec,
                                      UIWindow *_Nullable win,
                                      UIView *_Nullable anchor_view,
                                      UIViewController *_Nullable preview_vc);

}  // namespace nv::context_menu::apple

@interface NvContextMenuPassthroughContainer : UIView
@property (nonatomic, copy, nullable) void (^onLayout)(void);
@end

@interface NvIOSContextMenuPreviewController : UIViewController
@property (nonatomic, strong, nullable) UIView *contentView;
@property (nonatomic, assign) CGFloat cornerRadius;
@property (nonatomic, strong, nullable) UIColor *previewBackgroundColor;
@property (nonatomic, assign) nv::context_menu::PreviewSize sizeMode;
@property (nonatomic, copy, nullable) void (^onTeardown)(void);
@property (nonatomic, copy, nullable) void (^onLayout)(void);
@property (nonatomic, copy, nullable) void (^onWillDisappear)(id<UIViewControllerTransitionCoordinator> _Nullable coordinator);
@property (nonatomic, copy, nullable) void (^onHostViewLoaded)(UIView *hostView);
- (instancetype)initWithContentView:(UIView *)contentView
                      preferredSize:(CGSize)preferredSize
                       cornerRadius:(CGFloat)cornerRadius
                    backgroundColor:(nullable UIColor *)backgroundColor
                           sizeMode:(nv::context_menu::PreviewSize)sizeMode
                         onTeardown:(nullable void (^)(void))onTeardown;
@end

@interface NvIOSContextMenuDelegate : NSObject <UIContextMenuInteractionDelegate> {
 @public
  nv::context_menu::MenuSpec spec_;
  nv::context_menu::DeferredPayload deferred_;
}
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, weak, nullable) UIContextMenuInteraction *interaction;
/// Scrubs from the held trigger onto accessories (UIKit does the same for the menu's own rows).
@property (nonatomic, readonly) NvAppleTouchScrubber *touchScrubber;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NSMutableArray<NvDeferredCompletion> *> *pendingDeferred;
@property (nonatomic, strong, nullable) NvContextMenuPassthroughContainer *mountedAccessoryContainer;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
- (void)syncDismissRevision:(uint32_t)revision;
- (void)dismissActiveMenu;
- (void)resolvePendingDeferredElements;
- (void)syncMountedSurfaceBounds;
@end

#endif

NS_ASSUME_NONNULL_END
