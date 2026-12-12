#import "Internal.hpp"

#if !TARGET_OS_OSX

@interface NvIOSContextMenuPreviewController : UIViewController
@property (nonatomic, strong, nullable) UIView *snapshotView;
@property (nonatomic, assign) CGFloat cornerRadius;
- (instancetype)initWithContentView:(UIView *)contentView
                      preferredSize:(CGSize)preferredSize
                       cornerRadius:(CGFloat)cornerRadius;
@end

@implementation NvIOSContextMenuPreviewController

- (instancetype)initWithContentView:(UIView *)contentView
                      preferredSize:(CGSize)preferredSize
                       cornerRadius:(CGFloat)cornerRadius {
  if ((self = [super initWithNibName:nil bundle:nil])) {
    _snapshotView = contentView;
    _cornerRadius = cornerRadius;
    if (preferredSize.width > 0.0 && preferredSize.height > 0.0) {
      self.preferredContentSize = preferredSize;
    } else if (contentView.bounds.size.width > 0.0 && contentView.bounds.size.height > 0.0) {
      self.preferredContentSize = contentView.bounds.size;
    }
  }
  return self;
}

- (void)viewDidLoad {
  [super viewDidLoad];
  self.view.backgroundColor = [UIColor clearColor];
  if (self.cornerRadius >= 0.0) {
    self.view.layer.cornerRadius = self.cornerRadius;
    self.view.layer.masksToBounds = YES;
  }
  if (self.snapshotView != nil) {
    self.snapshotView.frame = self.view.bounds;
    self.snapshotView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    [self.view addSubview:self.snapshotView];
  }
}

@end

@implementation NvIOSContextMenuDelegate

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _host = host;
    _nodeId = nodeId;
    _interactive = YES;
    _pendingDeferred = [NSMutableDictionary dictionary];
  }
  return self;
}

- (void)invalidate {
  _host = nil;
  _nodeId = 0u;
  _interactive = NO;
  [_pendingDeferred removeAllObjects];
  [_mountedAuxiliaryOverlay removeFromSuperview];
  _mountedAuxiliaryOverlay = nil;
  spec_ = {};
  deferred_ = {};
}

- (void)_dispatchEvent:(uint32_t)eventId word0:(uint32_t)w0 hasWord:(BOOL)hasWord {
  if (self.host == nil || self.nodeId == 0u) return;
  [self.host dispatchTableEvent:eventId
                       forTable:NV_TABLE_CONTEXT_MENU_KEY
                         nodeId:self.nodeId
                          flags:0u
                        payload:(hasWord ? &w0 : nullptr)
                   payloadCount:(hasWord ? 1u : 0u)
                          bytes:nil];
}

- (NSArray<UIMenuElement *> *)_buildElements:(const std::vector<nv::context_menu::MenuItem> &)items {
  NSMutableArray<UIMenuElement *> *out = [NSMutableArray arrayWithCapacity:items.size()];
  __weak NvIOSContextMenuDelegate *weakSelf = self;
  NSMutableArray<UIMenuElement *> *inlineChunk = nil;

  auto flushChunk = [&]() {
    if (inlineChunk != nil && inlineChunk.count > 0u) {
      [out addObject:[UIMenu menuWithTitle:@""
                                     image:nil
                                identifier:nil
                                   options:UIMenuOptionsDisplayInline
                                  children:inlineChunk]];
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
      NSString *title = nv::context_menu::apple::nsstring_from_sv(it.title);
      UIImage *img = !it.icon.empty()
                         ? [UIImage systemImageNamed:nv::context_menu::apple::nsstring_from_sv(it.icon)]
                         : nil;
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
          act.subtitle = nv::context_menu::apple::nsstring_from_sv(it.subtitle);
        } else {
          act.discoverabilityTitle = nv::context_menu::apple::nsstring_from_sv(it.subtitle);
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
      NSString *title = nv::context_menu::apple::nsstring_from_sv(it.title);
      UIImage *img = !it.icon.empty()
                         ? [UIImage systemImageNamed:nv::context_menu::apple::nsstring_from_sv(it.icon)]
                         : nil;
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
                                 children:[self _buildElements:it.children]];
      if (!it.subtitle.empty()) {
        if (@available(iOS 15.0, *)) sub.subtitle = nv::context_menu::apple::nsstring_from_sv(it.subtitle);
      }
      el = sub;
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      const uint32_t defId = it.id;
      const auto *resolved = deferred_.find(defId);
      if (resolved != nullptr) {
        NSArray<UIMenuElement *> *ready = [self _buildElements:*resolved];
        if (inlineChunk != nil) [inlineChunk addObjectsFromArray:ready];
        else [out addObjectsFromArray:ready];
        continue;
      }
      if (@available(iOS 15.0, *)) {
        el = [UIDeferredMenuElement elementWithUncachedProvider:^(void (^completion)(NSArray<UIMenuElement *> *)) {
          NvIOSContextMenuDelegate *s = weakSelf;
          if (s == nil) { completion(@[]); return; }
          const auto *existing = s->deferred_.find(defId);
          if (existing != nullptr) { completion([s _buildElements:*existing]); return; }
          s.pendingDeferred[@(defId)] = [completion copy];
          [s _dispatchEvent:NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST word0:defId hasWord:YES];
        }];
      } else if (@available(iOS 14.0, *)) {
        el = [UIDeferredMenuElement elementWithProvider:^(void (^completion)(NSArray<UIMenuElement *> *)) {
          NvIOSContextMenuDelegate *s = weakSelf;
          if (s == nil) { completion(@[]); return; }
          s.pendingDeferred[@(defId)] = [completion copy];
          [s _dispatchEvent:NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST word0:defId hasWord:YES];
        }];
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
  for (NSNumber *key in [self.pendingDeferred.allKeys copy]) {
    const auto *resolved = deferred_.find(key.unsignedIntValue);
    if (resolved == nullptr) continue;
    NvDeferredCompletion cb = self.pendingDeferred[key];
    [self.pendingDeferred removeObjectForKey:key];
    if (cb != nil) cb([self _buildElements:*resolved]);
  }
}

- (nullable UIContextMenuConfiguration *)contextMenuInteraction:(UIContextMenuInteraction *)interaction
                                 configurationForMenuAtLocation:(CGPoint)location {
  (void)interaction;
  (void)location;
  if (!self.interactive || spec_.items.empty()) return nil;
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_OPEN word0:0u hasWord:NO];

  __weak NvIOSContextMenuDelegate *weakSelf = self;
  UIContextMenuContentPreviewProvider previewProvider = nil;
  if (spec_.preview.has_value()) {
    const auto pv = *spec_.preview;
    previewProvider = ^UIViewController *_Nullable {
      NvIOSContextMenuDelegate *s = weakSelf;
      if (s == nil || s.host == nil) return nil;
      UIView *src = pv.custom_node_id != 0u ? [s.host nativeViewForNodeId:pv.custom_node_id] : nil;
      if (src == nil) return nil;
      UIView *snap = [src snapshotViewAfterScreenUpdates:YES];
      if (snap == nil) return nil;
      const CGSize pref = CGSizeMake(pv.width > 0.0f ? pv.width : src.bounds.size.width,
                                     pv.height > 0.0f ? pv.height : src.bounds.size.height);
      const CGFloat radius = pv.border_radius >= 0.0f
                                 ? pv.border_radius
                                 : static_cast<CGFloat>(NV_CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX);
      return [[NvIOSContextMenuPreviewController alloc] initWithContentView:snap
                                                              preferredSize:pref
                                                               cornerRadius:radius];
    };
  }

  return [UIContextMenuConfiguration
      configurationWithIdentifier:nil
                  previewProvider:previewProvider
                   actionProvider:^UIMenu *_Nullable(NSArray<UIMenuElement *> *suggestedActions) {
                     (void)suggestedActions;
                     NvIOSContextMenuDelegate *s = weakSelf;
                     if (s == nil) return nil;
                     NSString *title = nv::context_menu::apple::nsstring_from_sv(s->spec_.title);
                     return [UIMenu menuWithTitle:title children:[s _buildElements:s->spec_.items]];
                   }];
}

- (nullable UITargetedPreview *)contextMenuInteraction:(UIContextMenuInteraction *)interaction
             previewForHighlightingMenuWithConfiguration:(UIContextMenuConfiguration *)configuration {
  (void)configuration;
  if (!spec_.preview.has_value() || spec_.preview->border_radius < 0.0f) return nil;
  UIView *v = interaction.view;
  if (v == nil) return nil;
  UIPreviewParameters *params = [[UIPreviewParameters alloc] init];
  params.visiblePath = [UIBezierPath bezierPathWithRoundedRect:v.bounds cornerRadius:spec_.preview->border_radius];
  params.backgroundColor = [UIColor clearColor];
  return [[UITargetedPreview alloc] initWithView:v parameters:params];
}

- (void)contextMenuInteraction:(UIContextMenuInteraction *)interaction
    willDisplayMenuForConfiguration:(UIContextMenuConfiguration *)configuration
                           animator:(nullable id<UIContextMenuInteractionAnimating>)animator {
  (void)configuration;
  if (spec_.auxiliary_preview_node_id != 0u && self.host != nil && interaction.view.window != nil) {
    UIView *auxSrc = [self.host nativeViewForNodeId:spec_.auxiliary_preview_node_id];
    UIView *auxSnap = auxSrc != nil ? [auxSrc snapshotViewAfterScreenUpdates:YES] : nil;
    if (auxSnap != nil) {
      UIWindow *win = interaction.view.window;
      const CGRect targetInWin = [interaction.view convertRect:interaction.view.bounds toView:win];
      const CGSize sz = auxSrc.bounds.size.width > 0.0 ? auxSrc.bounds.size : CGSizeMake(220.0, 48.0);
      const CGFloat x = fmax(8.0, fmin(CGRectGetMidX(targetInWin) - sz.width * 0.5, win.bounds.size.width - sz.width - 8.0));
      const CGFloat y = fmax(44.0, CGRectGetMinY(targetInWin) - sz.height - 12.0);
      auxSnap.frame = CGRectMake(x, y, sz.width, sz.height);
      auxSnap.alpha = 0.0;
      [win addSubview:auxSnap];
      self.mountedAuxiliaryOverlay = auxSnap;
      [animator addAnimations:^{ auxSnap.alpha = 1.0; }];
    }
  }
  __weak NvIOSContextMenuDelegate *weakSelf = self;
  [animator addCompletion:^{
    [weakSelf _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_OPEN word0:0u hasWord:NO];
  }];
}

- (void)contextMenuInteraction:(UIContextMenuInteraction *)interaction
    willPerformPreviewActionForMenuWithConfiguration:(UIContextMenuConfiguration *)configuration
                                            animator:(id<UIContextMenuInteractionCommitAnimating>)animator {
  (void)interaction;
  (void)configuration;
  const auto style = spec_.preview.has_value() ? spec_.preview->commit_style
                                               : nv::context_menu::PreviewCommitStyle::Dismiss;
  animator.preferredCommitStyle = (style == nv::context_menu::PreviewCommitStyle::Pop)
                                      ? UIContextMenuInteractionCommitStylePop
                                      : UIContextMenuInteractionCommitStyleDismiss;
  __weak NvIOSContextMenuDelegate *weakSelf = self;
  [animator addCompletion:^{
    [weakSelf _dispatchEvent:NV_CONTEXT_MENU_EVENT_PREVIEW_COMMIT word0:0u hasWord:NO];
  }];
}

- (void)contextMenuInteraction:(UIContextMenuInteraction *)interaction
       willEndForConfiguration:(UIContextMenuConfiguration *)configuration
                      animator:(nullable id<UIContextMenuInteractionAnimating>)animator {
  (void)interaction;
  (void)configuration;
  [self _dispatchEvent:NV_CONTEXT_MENU_EVENT_WILL_CLOSE word0:0u hasWord:NO];
  UIView *aux = self.mountedAuxiliaryOverlay;
  self.mountedAuxiliaryOverlay = nil;
  if (aux != nil) [animator addAnimations:^{ aux.alpha = 0.0; }];
  __weak NvIOSContextMenuDelegate *weakSelf = self;
  [animator addCompletion:^{
    [aux removeFromSuperview];
    [weakSelf.pendingDeferred removeAllObjects];
    [weakSelf _dispatchEvent:NV_CONTEXT_MENU_EVENT_DID_CLOSE word0:0u hasWord:NO];
  }];
}

@end

#endif
