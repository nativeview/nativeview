#import "Internal.hpp"

#if TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)

#include <unordered_set>
#include <vector>

using nv::context_menu::apple::MountedUiViewRecord;
using nv::context_menu::apple::apply_uikit_element_size;
using nv::context_menu::apple::build_uikit_menu_icon;
using nv::context_menu::apple::capture_ui_view_record;
using nv::context_menu::apple::layout_uikit_mounted_accessories;
using nv::context_menu::apple::resolve_uikit_overlay_window;
using nv::context_menu::apple::restore_ui_view_record;
using nv::context_menu::apple::uikit_animate_accessories_in;
using nv::context_menu::apple::uikit_color_from_rgba;
using nv::context_menu::apple::uikit_make_targeted_preview;
using nv::context_menu::apple::uikit_mount_accessory_slots;
using nv::context_menu::apple::uikit_resolve_preview_preferred_size;

@implementation NvIOSContextMenuDelegate {
  std::vector<MountedUiViewRecord> mountedAccessories_;
  std::optional<MountedUiViewRecord> mountedPreview_;
  uint64_t previewToken_;
  uint64_t presentationToken_;
  uint32_t lastDismissRevision_;
  BOOL hasDismissRevision_;
  BOOL isDismissing_;
  BOOL accessoriesHiddenForDismissal_;
  __weak NvIOSContextMenuPreviewController *activePreviewController_;
  UIView *activeScrubControl_;
}

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _pendingDeferred = [NSMutableDictionary dictionary];
    _touchScrubber = [[NvAppleTouchScrubber alloc] initWithHost:host];
    __weak NvIOSContextMenuDelegate *weakSelf = self;
    _touchScrubber.nodeUnderTouch = ^uint32_t(UITouch *touch) { return [weakSelf _accessoryNodeUnderTouch:touch]; };
    _touchScrubber.driveControlAtTouch = ^BOOL(UITouch *_Nullable touch, NvInteractionEvent kind) {
      return [weakSelf _driveAccessoryControlForTouch:touch kind:kind];
    };
    _touchScrubber.onEnd = ^{ [weakSelf _settleAccessories]; };
    previewToken_ = presentationToken_ = 0u;
    lastDismissRevision_ = 0u;
    hasDismissRevision_ = isDismissing_ = accessoriesHiddenForDismissal_ = NO;
  }
  return self;
}

- (void)dealloc {
  [self _restoreAllNow];
}

- (void)_cancelPendingDeferred {
  NSDictionary<NSNumber *, NSMutableArray<NvDeferredCompletion> *> *snapshot = [self.pendingDeferred copy];
  [self.pendingDeferred removeAllObjects];
  for (NSMutableArray<NvDeferredCompletion> *list in snapshot.allValues) {
    for (NvDeferredCompletion cb in list) {
      if (cb != nil) cb(@[]);
    }
  }
}

- (void)_restoreAccessoriesNow {
  [_touchScrubber cancelScrub];
  nv::apple::scrub_drive_native_control(nil, CGPointZero, NV_INTERACTION_EVENT_POINTER_CANCEL, &activeScrubControl_);
  accessoriesHiddenForDismissal_ = NO;
  NvAppleComponentHost *host = self.host;
  for (auto it = mountedAccessories_.rbegin(); it != mountedAccessories_.rend(); ++it) {
    if (host != nil && it->node_id != 0u) [host setNodeId:it->node_id externallyHosted:NO];
    restore_ui_view_record(*it);
  }
  mountedAccessories_.clear();
  _mountedAccessoryContainer.onLayout = nil;
  [_mountedAccessoryContainer removeFromSuperview];
  _mountedAccessoryContainer = nil;
}

- (void)_hideAccessoriesForDismissal {
  isDismissing_ = YES;
  [_touchScrubber cancelScrub];
  nv::apple::scrub_drive_native_control(nil, CGPointZero, NV_INTERACTION_EVENT_POINTER_CANCEL, &activeScrubControl_);
  if (accessoriesHiddenForDismissal_ || mountedAccessories_.empty()) return;
  accessoriesHiddenForDismissal_ = YES;
  _mountedAccessoryContainer.userInteractionEnabled = NO;
  const BOOL instant = UIAccessibilityIsReduceMotionEnabled();
  const uint64_t token = presentationToken_;
  __weak NvIOSContextMenuDelegate *weakSelf = self;
  auto hideSlots = ^{
    for (const auto &rec : mountedAccessories_) {
      UIView *slot = rec.slot_view;
      if (slot == nil) continue;
      slot.userInteractionEnabled = NO;
      slot.alpha = 0.0;
      if (instant || rec.accessory.transition == nv::context_menu::AccessoryTransition::None) slot.hidden = YES;
      else slot.transform = nv::context_menu::apple::uikit_accessory_hidden_transform(rec.accessory.transition, rec.resolved_visual_edge);
    }
  };
  if (instant) {
    hideSlots();
    _mountedAccessoryContainer.hidden = YES;
  } else {
    [UIView animateWithDuration:0.12 delay:0.0
                        options:UIViewAnimationOptionBeginFromCurrentState
                     animations:hideSlots
                     completion:^(BOOL) {
                       NvIOSContextMenuDelegate *s = weakSelf;
                       if (s != nil && s->presentationToken_ == token && s->isDismissing_) {
                         s->_mountedAccessoryContainer.hidden = YES;
                       }
                     }];
  }
}

- (void)_restorePreviewNow {
  ++previewToken_;
  NvAppleComponentHost *host = self.host;
  if (mountedPreview_.has_value()) {
    const MountedUiViewRecord rec = *mountedPreview_;
    mountedPreview_.reset();
    if (host != nil && rec.node_id != 0u) [host setNodeId:rec.node_id externallyHosted:NO];
    restore_ui_view_record(rec);
  }
  if (activePreviewController_ != nil) {
    activePreviewController_.onLayout = nil;
    activePreviewController_.onWillDisappear = nil;
    activePreviewController_.onHostViewLoaded = nil;
  }
  activePreviewController_ = nil;
}

- (nullable UIView *)_resolvedAnchorViewForInteraction:(nullable UIContextMenuInteraction *)interaction {
  if (spec_.preview.has_value() && spec_.preview->target_node_id != 0u && self.host != nil) {
    UIView *target = [self.host nativeViewForNodeId:spec_.preview->target_node_id];
    if (target != nil && target.window != nil) return target;
  }
  return interaction.view;
}

- (void)_relayoutAccessoriesIfToken:(uint64_t)token {
  if (presentationToken_ != token || mountedAccessories_.empty()) return;
  UIView *overlay = self.mountedAccessoryContainer;
  UIView *anchor = [self _resolvedAnchorViewForInteraction:self.interaction];
  UIWindow *win = overlay.window ?: resolve_uikit_overlay_window(anchor);
  if (win == nil) return;
  if (overlay != nil && overlay.superview == win) {
    [win bringSubviewToFront:overlay];
  }
  layout_uikit_mounted_accessories(mountedAccessories_, spec_, win, anchor, activePreviewController_);
  [_touchScrubber resample];
}

/// UIKit leans the lifted preview towards the dragging finger and lets it spring back on release,
/// without a layout pass: the accessories spring back with it.
- (void)_settleAccessories {
  if (isDismissing_ || mountedAccessories_.empty()) return;
  __weak NvIOSContextMenuDelegate *weakSelf = self;
  const uint64_t token = presentationToken_;
  // After UIKit handled the same touch.
  dispatch_async(dispatch_get_main_queue(), ^{
    NvIOSContextMenuDelegate *s = weakSelf;
    if (s == nil || s->isDismissing_ || UIAccessibilityIsReduceMotionEnabled()) {
      [s _relayoutAccessoriesIfToken:token];
      return;
    }
    [UIView animateWithDuration:0.4
                          delay:0.0
         usingSpringWithDamping:0.8
          initialSpringVelocity:0.0
                        options:UIViewAnimationOptionAllowUserInteraction | UIViewAnimationOptionBeginFromCurrentState
                     animations:^{ [weakSelf _relayoutAccessoriesIfToken:token]; }
                     completion:nil];
  });
}

- (uint32_t)_accessoryNodeUnderTouch:(UITouch *)touch {
  if (isDismissing_) return 0u;
  for (auto it = mountedAccessories_.rbegin(); it != mountedAccessories_.rend(); ++it) {
    UIView *slot = it->accessory.interactive ? it->slot_view : nil;
    if (slot.window == nil) continue;
    const uint32_t node = nv::apple::scrub_target_in_view(slot, [touch locationInView:slot], self.host);
    if (node != 0u) return node;
  }
  return 0u;
}

- (void)_restoreAccessoriesAfterCancelledDismissal {
  if (!accessoriesHiddenForDismissal_ || mountedAccessories_.empty()) return;
  isDismissing_ = accessoriesHiddenForDismissal_ = NO;
  _mountedAccessoryContainer.hidden = NO; _mountedAccessoryContainer.userInteractionEnabled = YES;
  for (const auto &rec : mountedAccessories_) {
    if (UIView *s = rec.slot_view) { s.hidden = NO; s.userInteractionEnabled = rec.accessory.interactive; s.alpha = 1.0; s.transform = CGAffineTransformIdentity; }
  }
}

- (void)_handlePreviewWillDisappear:(nullable id<UIViewControllerTransitionCoordinator>)coordinator {
  const uint64_t token = presentationToken_;
  [self _hideAccessoriesForDismissal];
  if (coordinator == nil) return;
  __weak NvIOSContextMenuDelegate *weakSelf = self;
  [coordinator animateAlongsideTransition:nil completion:^(id<UIViewControllerTransitionCoordinatorContext> ctx) {
    if (NvIOSContextMenuDelegate *s = weakSelf; s != nil && s->presentationToken_ == token && ctx.isCancelled) [s _restoreAccessoriesAfterCancelledDismissal];
  }];
}

- (BOOL)_driveAccessoryControlForTouch:(nullable UITouch *)touch kind:(NvInteractionEvent)kind {
  if (isDismissing_ || touch == nil || kind == NV_INTERACTION_EVENT_POINTER_CANCEL) {
    (void)nv::apple::scrub_drive_native_control(nil, CGPointZero, NV_INTERACTION_EVENT_POINTER_CANCEL, &activeScrubControl_);
    return NO;
  }
  for (auto it = mountedAccessories_.rbegin(); it != mountedAccessories_.rend(); ++it) {
    UIView *slot = it->accessory.interactive ? it->slot_view : nil;
    if (slot.window == nil) continue;
    const CGPoint local = [touch locationInView:slot];
    if (CGRectContainsPoint(slot.bounds, local)) return nv::apple::scrub_drive_native_control(slot, local, kind, &activeScrubControl_) ? YES : NO;
  }
  (void)nv::apple::scrub_drive_native_control(nil, CGPointZero, NV_INTERACTION_EVENT_POINTER_CANCEL, &activeScrubControl_);
  return NO;
}

- (void)syncMountedSurfaceBounds {
  if (activePreviewController_ != nil && activePreviewController_.viewIfLoaded != nil) {
    UIView *cv = activePreviewController_.contentView;
    if (cv != nil && cv.superview == activePreviewController_.view &&
        !CGRectEqualToRect(cv.frame, activePreviewController_.view.bounds)) {
      cv.frame = activePreviewController_.view.bounds;
    }
  }
  if (!mountedAccessories_.empty()) {
    [self _relayoutAccessoriesIfToken:presentationToken_];
  }
}

- (void)_restorePreviewIfToken:(uint64_t)token {
  if (previewToken_ != token) return;
  [self _restorePreviewNow];
}

- (void)_restoreAllNow {
  [self _restoreAccessoriesNow];
  [self _restorePreviewNow];
}

- (void)syncDismissRevision:(uint32_t)revision {
  if (nv::context_menu::apple::should_dismiss_for_revision(hasDismissRevision_, lastDismissRevision_, revision)) {
    [self dismissActiveMenu];
  }
}

- (void)dismissActiveMenu {
  UIContextMenuInteraction *interaction = self.interaction;
  if (interaction != nil) {
    [interaction dismissMenu];
  }
}

- (void)invalidate {
  ++presentationToken_;
  isDismissing_ = YES;
  [self dismissActiveMenu];
  [self _restoreAllNow];
  [_touchScrubber.view removeGestureRecognizer:_touchScrubber];
  _host = nil;
  _interaction = nil;
  _nodeId = 0u;
  _interactive = NO;
  [self _cancelPendingDeferred];
  spec_ = {};
  deferred_ = {};
}

- (void)_dispatchEvent:(uint32_t)eventId word0:(uint32_t)w0 hasWord:(BOOL)hasWord {
  nv::context_menu::apple::dispatch_event(self.host, self.nodeId, eventId, w0, hasWord);
}

- (void)_enqueueDeferred:(uint32_t)defId completion:(NvDeferredCompletion)completion {
  NSMutableArray<NvDeferredCompletion> *list = self.pendingDeferred[@(defId)];
  const BOOL firstForId = (list == nil);
  if (list == nil) {
    list = [NSMutableArray array];
    self.pendingDeferred[@(defId)] = list;
  }
  [list addObject:[completion copy]];
  if (firstForId) {
    [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST word0:defId hasWord:YES];
  }
}

- (NSArray<UIMenuElement *> *)_buildElements:(const std::vector<nv::context_menu::MenuItem> &)items
                                       depth:(size_t)depth
                                     visited:(std::unordered_set<uint32_t> &)visited
                           parentElementSize:(nv::context_menu::MenuElementSize)parentElementSize {
  if (depth > nv::context_menu::kMaxDepth) return @[];
  NSMutableArray<UIMenuElement *> *out = [NSMutableArray arrayWithCapacity:items.size()];
  __weak NvIOSContextMenuDelegate *weakSelf = self;
  NSMutableArray<UIMenuElement *> *inlineChunk = nil;

  auto flushChunk = [&]() {
    if (inlineChunk != nil && inlineChunk.count > 0u) {
      UIMenu *chunkMenu = [UIMenu menuWithTitle:@""
                                          image:nil
                                     identifier:nil
                                        options:UIMenuOptionsDisplayInline
                                       children:inlineChunk];
      apply_uikit_element_size(chunkMenu, parentElementSize);
      [out addObject:chunkMenu];
      inlineChunk = nil;
    }
  };

  for (const auto &it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      flushChunk();
      inlineChunk = [NSMutableArray array];
      continue;
    }

    UIMenuElement *el = nil;
    if (it.kind == nv::context_menu::kElementAction) {
      NSString *title = nv::host::apple::nsstring_from_utf8_or_empty(it.title);
      UIImage *img = build_uikit_menu_icon(it.icon, it.icon_color, it.icon_rendering);
      const uint32_t actId = it.id;
      UIAction *act = [UIAction actionWithTitle:title
                                          image:img
                                     identifier:nil
                                        handler:^(__kindof UIAction *action) {
                                          (void)action;
                                          NvIOSContextMenuDelegate *s = weakSelf;
                                          if (s != nil && s.interactive) {
                                            [s _dispatchEvent:NV_CONTEXT_MENU_EVENT_ACTION word0:actId hasWord:YES];
                                          }
                                        }];
      if (!it.subtitle.empty()) {
        if (@available(iOS 15.0, *)) {
          act.subtitle = nv::host::apple::nsstring_from_utf8_or_empty(it.subtitle);
        } else {
          act.discoverabilityTitle = nv::host::apple::nsstring_from_utf8_or_empty(it.subtitle);
        }
      }
      UIMenuElementAttributes attrs = 0;
      if (it.is_destructive()) attrs |= UIMenuElementAttributesDestructive;
      if (it.is_disabled()) attrs |= UIMenuElementAttributesDisabled;
      if (it.is_hidden()) attrs |= UIMenuElementAttributesHidden;
      if (it.keeps_menu_presented()) {
        if (@available(iOS 16.0, *)) attrs |= UIMenuElementAttributesKeepsMenuPresented;
      }
      act.attributes = attrs;
      switch (it.state) {
        case nv::context_menu::MenuItemState::On: act.state = UIMenuElementStateOn; break;
        case nv::context_menu::MenuItemState::Mixed: act.state = UIMenuElementStateMixed; break;
        case nv::context_menu::MenuItemState::Off: act.state = UIMenuElementStateOff; break;
      }
      el = act;
    } else if (it.kind == nv::context_menu::kElementSubmenu) {
      NSString *title = nv::host::apple::nsstring_from_utf8_or_empty(it.title);
      UIImage *img = build_uikit_menu_icon(it.icon, it.icon_color, it.icon_rendering);
      UIMenuOptions opts = 0;
      if (it.is_display_inline()) opts |= UIMenuOptionsDisplayInline;
      if (it.is_destructive()) opts |= UIMenuOptionsDestructive;
      if (it.is_single_selection()) {
        if (@available(iOS 15.0, *)) opts |= UIMenuOptionsSingleSelection;
      }
      UIMenu *sub = [UIMenu menuWithTitle:title
                                    image:img
                               identifier:nil
                                  options:opts
                                 children:[self _buildElements:it.children
                                                         depth:depth + 1u
                                                       visited:visited
                                             parentElementSize:it.preferred_element_size]];
      if (!it.subtitle.empty()) {
        if (@available(iOS 15.0, *)) sub.subtitle = nv::host::apple::nsstring_from_utf8_or_empty(it.subtitle);
      }
      apply_uikit_element_size(sub, it.preferred_element_size);
      el = sub;
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      const uint32_t defId = it.id;
      if (visited.contains(defId)) continue;
      const auto *resolved = deferred_.find(defId);
      if (resolved != nullptr) {
        visited.insert(defId);
        NSArray<UIMenuElement *> *ready = [self _buildElements:*resolved
                                                         depth:depth + 1u
                                                       visited:visited
                                             parentElementSize:parentElementSize];
        visited.erase(defId);
        if (inlineChunk != nil) [inlineChunk addObjectsFromArray:ready];
        else [out addObjectsFromArray:ready];
        continue;
      }
      auto providerBlock = ^(void (^completion)(NSArray<UIMenuElement *> *)) {
        NvIOSContextMenuDelegate *s = weakSelf;
        if (s == nil) { completion(@[]); return; }
        const auto *existing = s->deferred_.find(defId);
        if (existing != nullptr) {
          std::unordered_set<uint32_t> localVisited{defId};
          completion([s _buildElements:*existing
                                 depth:depth + 1u
                               visited:localVisited
                     parentElementSize:parentElementSize]);
          return;
        }
        [s _enqueueDeferred:defId completion:completion];
      };
      if (@available(iOS 15.0, *)) {
        el = [UIDeferredMenuElement elementWithUncachedProvider:providerBlock];
      } else if (@available(iOS 14.0, *)) {
        el = [UIDeferredMenuElement elementWithProvider:providerBlock];
      }
    }

    if (el != nil) {
      if (inlineChunk != nil) [inlineChunk addObject:el];
      else [out addObject:el];
    }
  }
  flushChunk();
  return out;
}

- (void)resolvePendingDeferredElements {
  if (self.pendingDeferred.count == 0u) return;
  BOOL resolvedAny = NO;
  for (NSNumber *key in [self.pendingDeferred.allKeys copy]) {
    const uint32_t defId = key.unsignedIntValue;
    const auto *resolved = deferred_.find(defId);
    if (resolved == nullptr) continue;
    NSMutableArray<NvDeferredCompletion> *list = self.pendingDeferred[key];
    [self.pendingDeferred removeObjectForKey:key];
    for (NvDeferredCompletion cb in list) {
      if (cb != nil) {
        std::unordered_set<uint32_t> visited{defId};
        cb([self _buildElements:*resolved
                          depth:0u
                        visited:visited
              parentElementSize:spec_.preferred_element_size]);
        resolvedAny = YES;
      }
    }
  }
  if (resolvedAny && !mountedAccessories_.empty()) {
    const uint64_t token = presentationToken_;
    __weak NvIOSContextMenuDelegate *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{ [weakSelf _relayoutAccessoriesIfToken:token]; });
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, static_cast<int64_t>(0.35 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
      [UIView animateWithDuration:0.18 delay:0.0
                          options:(UIViewAnimationOptionBeginFromCurrentState | UIViewAnimationOptionAllowUserInteraction)
                       animations:^{ [weakSelf _relayoutAccessoriesIfToken:token]; } completion:nil];
    });
  }
}

- (nullable UIContextMenuConfiguration *)contextMenuInteraction:(UIContextMenuInteraction *)interaction
                                 configurationForMenuAtLocation:(CGPoint)location {
  (void)location;
  if (!self.interactive || spec_.items.empty()) return nil;
  self.interaction = interaction;
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_OPEN word0:0u hasWord:NO];

  __weak NvIOSContextMenuDelegate *weakSelf = self;
  __weak UIView *weakTarget = interaction.view;
  UIContextMenuContentPreviewProvider previewProvider = nil;
  if (spec_.preview.has_value()) {
    const auto pv = *spec_.preview;
    previewProvider = ^UIViewController *_Nullable {
      NvIOSContextMenuDelegate *s = weakSelf;
      if (s == nil || s.host == nil) return nil;
      UIView *src = pv.custom_node_id != 0u ? [s.host nativeViewForNodeId:pv.custom_node_id] : nil;
      if (src == nil) return nil;

      const CGSize pref = uikit_resolve_preview_preferred_size(pv, src, weakTarget);
      const CGFloat radius = pv.border_radius >= 0.0f
                                 ? pv.border_radius
                                 : static_cast<CGFloat>(NV_CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX);
      UIColor *bgColor = pv.background_color.has_value() ? uikit_color_from_rgba(*pv.background_color) : nil;

      UIView *targetView = weakTarget;
      const BOOL canLiveMount = (targetView == nil || (src != targetView && ![targetView isDescendantOfView:src]));
      if (canLiveMount) {
        [s _restorePreviewNow];
        s->mountedPreview_ = capture_ui_view_record(pv.custom_node_id, src);
        [s.host setNodeId:pv.custom_node_id externallyHosted:YES];
        const uint64_t pvTok = ++s->previewToken_;
        src.hidden = NO; src.transform = CGAffineTransformIdentity; src.alpha = 1.0; src.layer.opacity = 1.0f; src.userInteractionEnabled = YES;
        if ([src isKindOfClass:[NvAppleContainerView class]]) ((NvAppleContainerView *)src).nvPointerEventsNone = NO;
        NvIOSContextMenuPreviewController *vc = [[NvIOSContextMenuPreviewController alloc]
            initWithContentView:src preferredSize:pref cornerRadius:radius backgroundColor:bgColor sizeMode:pv.size_mode
                     onTeardown:^{ [weakSelf _restorePreviewIfToken:pvTok]; }];
        vc.onHostViewLoaded = ^(UIView *hostView) {
          NvIOSContextMenuDelegate *strongSelf = weakSelf;
          if (strongSelf != nil && strongSelf->previewToken_ == pvTok && strongSelf->mountedPreview_.has_value()) {
            strongSelf->mountedPreview_->slot_view = hostView;
          }
        };
        vc.onLayout = ^{
          NvIOSContextMenuDelegate *strongSelf = weakSelf;
          if (strongSelf != nil) [strongSelf _relayoutAccessoriesIfToken:strongSelf->presentationToken_];
        };
        vc.onWillDisappear = ^(id<UIViewControllerTransitionCoordinator> _Nullable coord) { [weakSelf _handlePreviewWillDisappear:coord]; };
        s->activePreviewController_ = vc;
        return vc;
      }

      const CGFloat prevAlpha = src.alpha;
      const float prevLayerOp = src.layer.opacity;
      const BOOL prevHidden = src.hidden;
      src.hidden = NO; src.alpha = 1.0; src.layer.opacity = 1.0f;
      UIView *snap = [src snapshotViewAfterScreenUpdates:YES];
      src.alpha = prevAlpha; src.layer.opacity = prevLayerOp; src.hidden = prevHidden;
      if (snap == nil) return nil;
      NvIOSContextMenuPreviewController *vc = [[NvIOSContextMenuPreviewController alloc]
          initWithContentView:snap preferredSize:pref cornerRadius:radius backgroundColor:bgColor sizeMode:pv.size_mode onTeardown:nil];
      vc.onWillDisappear = ^(id<UIViewControllerTransitionCoordinator> _Nullable coord) { [weakSelf _handlePreviewWillDisappear:coord]; };
      s->activePreviewController_ = vc;
      return vc;
    };
  }

  return [UIContextMenuConfiguration
      configurationWithIdentifier:nil
                  previewProvider:previewProvider
                   actionProvider:^UIMenu *_Nullable(NSArray<UIMenuElement *> *suggestedActions) {
                     (void)suggestedActions;
                     NvIOSContextMenuDelegate *s = weakSelf;
                     if (s == nil) return nil;
                     NSString *title = nv::host::apple::nsstring_from_utf8_or_empty(s->spec_.title);
                     std::unordered_set<uint32_t> visited;
                     UIMenu *root = [UIMenu menuWithTitle:title
                                                 children:[s _buildElements:s->spec_.items
                                                                      depth:0u
                                                                    visited:visited
                                                          parentElementSize:s->spec_.preferred_element_size]];
                     apply_uikit_element_size(root, s->spec_.preferred_element_size);
                     return root;
                   }];
}

- (nullable UITargetedPreview *)_targetedPreviewForInteraction:(UIContextMenuInteraction *)interaction {
  return uikit_make_targeted_preview(spec_, [self _resolvedAnchorViewForInteraction:interaction]);
}

- (nullable UITargetedPreview *)contextMenuInteraction:(UIContextMenuInteraction *)interaction
             previewForHighlightingMenuWithConfiguration:(UIContextMenuConfiguration *)configuration {
  (void)configuration;
  return [self _targetedPreviewForInteraction:interaction];
}

- (nullable UITargetedPreview *)contextMenuInteraction:(UIContextMenuInteraction *)interaction
              previewForDismissingMenuWithConfiguration:(UIContextMenuConfiguration *)configuration {
  (void)configuration;
  return [self _targetedPreviewForInteraction:interaction];
}

- (void)contextMenuInteraction:(UIContextMenuInteraction *)interaction
    willDisplayMenuForConfiguration:(UIContextMenuConfiguration *)configuration
                           animator:(nullable id<UIContextMenuInteractionAnimating>)animator {
  (void)configuration;
  self.interaction = interaction;
  const uint64_t token = ++presentationToken_;
  isDismissing_ = accessoriesHiddenForDismissal_ = NO;
  [self _restoreAccessoriesNow];

  UIView *anchor = [self _resolvedAnchorViewForInteraction:interaction];
  UIWindow *win = resolve_uikit_overlay_window(anchor);
  if (!spec_.accessories.empty() && self.host != nil && win != nil) {
    NvContextMenuPassthroughContainer *overlay = [[NvContextMenuPassthroughContainer alloc] initWithFrame:win.bounds];
    overlay.backgroundColor = [UIColor clearColor];
    overlay.opaque = NO;
    overlay.userInteractionEnabled = YES;
    overlay.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;

    const uint32_t previewNodeId = mountedPreview_.has_value() ? mountedPreview_->node_id : 0u;
    uikit_mount_accessory_slots(spec_, self.host, interaction.view, previewNodeId, overlay, mountedAccessories_);

    if (!mountedAccessories_.empty()) {
      __weak NvIOSContextMenuDelegate *weakSelf = self;
      overlay.onLayout = ^{ [weakSelf _relayoutAccessoriesIfToken:token]; };
      if (activePreviewController_ != nil) activePreviewController_.onLayout = ^{ [weakSelf _relayoutAccessoriesIfToken:token]; };
      [win addSubview:overlay];
      [win bringSubviewToFront:overlay];
      self.mountedAccessoryContainer = overlay;
      layout_uikit_mounted_accessories(mountedAccessories_, spec_, win, anchor, activePreviewController_);
      uikit_animate_accessories_in(
          mountedAccessories_, animator,
          ^BOOL { NvIOSContextMenuDelegate *s = weakSelf; return s != nil && s->presentationToken_ == token && !s->isDismissing_; },
          ^{ [weakSelf _relayoutAccessoriesIfToken:token]; });
      dispatch_async(dispatch_get_main_queue(), ^{ [weakSelf _relayoutAccessoriesIfToken:token]; });
      dispatch_after(dispatch_time(DISPATCH_TIME_NOW, static_cast<int64_t>(0.25 * NSEC_PER_SEC)),
                     dispatch_get_main_queue(), ^{ [weakSelf _relayoutAccessoriesIfToken:token]; });
    }
  }

  [_touchScrubber beginScrub];

  if (animator != nil) {
    __weak NvIOSContextMenuDelegate *weakSelf = self;
    [animator addCompletion:^{
      NvIOSContextMenuDelegate *s = weakSelf;
      if (s == nil || s->presentationToken_ != token) return;
      [s _relayoutAccessoriesIfToken:token];
      [s _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_OPEN word0:0u hasWord:NO];
    }];
  } else {
    [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_OPEN word0:0u hasWord:NO];
  }
}

- (void)contextMenuInteraction:(UIContextMenuInteraction *)interaction
    willPerformPreviewActionForMenuWithConfiguration:(UIContextMenuConfiguration *)configuration
                                            animator:(id<UIContextMenuInteractionCommitAnimating>)animator {
  (void)interaction; (void)configuration;
  [self _hideAccessoriesForDismissal];
  const auto style = spec_.preview.has_value() ? spec_.preview->commit_style
                                               : nv::context_menu::PreviewCommitStyle::Dismiss;
  animator.preferredCommitStyle = (style == nv::context_menu::PreviewCommitStyle::Pop)
                                      ? UIContextMenuInteractionCommitStylePop
                                      : UIContextMenuInteractionCommitStyleDismiss;
  __weak NvIOSContextMenuDelegate *weakSelf = self;
  [animator addCompletion:^{ [weakSelf _dispatchEvent:NV_CONTEXT_MENU_EVENT_PREVIEW_COMMIT word0:0u hasWord:NO]; }];
}

- (void)contextMenuInteraction:(UIContextMenuInteraction *)interaction
       willEndForConfiguration:(UIContextMenuConfiguration *)configuration
                      animator:(nullable id<UIContextMenuInteractionAnimating>)animator {
  (void)interaction; (void)configuration;
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_CLOSE word0:0u hasWord:NO];
  const uint64_t token = presentationToken_;
  [self _hideAccessoriesForDismissal];
  auto finish = ^{
    [self _restoreAllNow]; [self _cancelPendingDeferred];
    [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_CLOSE word0:0u hasWord:NO];
  };
  if (animator != nil) {
    __weak NvIOSContextMenuDelegate *weakSelf = self;
    [animator addCompletion:^{
      if (NvIOSContextMenuDelegate *s = weakSelf; s != nil && s->presentationToken_ == token) {
        [s _restoreAllNow]; [s _cancelPendingDeferred]; [s _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_CLOSE word0:0u hasWord:NO];
      }
    }];
  } else finish();
}

@end

#endif
