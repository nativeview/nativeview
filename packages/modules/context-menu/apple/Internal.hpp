#pragma once

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/context_menu/state.hpp>
#include <nv/host/platform/apple_objc.hpp>

#include <span>
#include <string_view>

NS_ASSUME_NONNULL_BEGIN

namespace nv::context_menu::apple {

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

}  // namespace nv::context_menu::apple

#if TARGET_OS_OSX

@interface NvMacContextMenuTarget : NSObject <NSMenuDelegate> {
 @public
  nv::context_menu::MenuSpec spec_;
  nv::context_menu::DeferredPayload deferred_;
}
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, strong, nullable) NSMenu *activeMenu;
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NSMutableArray<NSMenuItem *> *> *deferredPlaceholders;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
- (nullable NSMenu *)buildContextMenu;
- (void)applyDeferredResolutionsLive;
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
- (void)handleLongPress:(UILongPressGestureRecognizer *)recognizer;
- (void)resolvePendingDeferredElements;
@end

#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)

typedef void (^NvDeferredCompletion)(NSArray<UIMenuElement *> *elements);

@interface NvIOSContextMenuDelegate : NSObject <UIContextMenuInteractionDelegate> {
 @public
  nv::context_menu::MenuSpec spec_;
  nv::context_menu::DeferredPayload deferred_;
}
@property (nonatomic, weak, nullable) NvAppleComponentHost *host;
@property (nonatomic, assign) uint32_t nodeId;
@property (nonatomic, assign) BOOL interactive;
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NSMutableArray<NvDeferredCompletion> *> *pendingDeferred;
@property (nonatomic, strong, nullable) UIView *mountedAuxiliaryOverlay;

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId;
- (void)invalidate;
- (void)resolvePendingDeferredElements;
@end

#endif

NS_ASSUME_NONNULL_END
