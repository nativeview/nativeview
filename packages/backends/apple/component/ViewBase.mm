#import "ViewBaseInternal.h"
#import "HostInternal.h"
#if TARGET_OS_OSX
#import <nv/apple/mac_label_field.h>
#endif
#import <nv/apple/node_press.h>
#import <nv/apple/paint_host_view.h>
#import <nv/apple/support.h>

#include <cmath>

BOOL nv::apple::notify_responder_focus(BOOL ok, NvAppleComponentHost *host, uint32_t nodeId, BOOL focused) {
  if (ok && nodeId != 0u && host != nil && !host.isReconciling) {
    [host dispatchFocusOnNodeId:nodeId focused:focused];
  }
  return ok;
}

@implementation NvAppleNodePressRecognizer
@end

@implementation NvAppleContainerView
#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
- (BOOL)wantsUpdateLayer { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }
- (void)mouseDown:(NSEvent *)event {
  if (nv_apple_maybe_dismiss_selection_editor_for_hit(self.window, self)) return;
  [super mouseDown:event];
}
/// `-[NSWindow sendEvent:]` asks this on mouse-down before making the clicked view first
/// responder: a `keep_focus_on_press` view declines only for that press (Tab / programmatic focus
/// still land), so clicking a toolbar button leaves the editor focused.
- (BOOL)acceptsFirstResponder {
  if (!self.nvFocusable) return NO;
  if (!self.nvKeepFocusOnPress) return YES;
  switch (NSApp.currentEvent.type) {
    case NSEventTypeLeftMouseDown:
    case NSEventTypeRightMouseDown:
    case NSEventTypeOtherMouseDown: return NO;
    default: return YES;
  }
}
- (BOOL)canBecomeKeyView { return self.nvFocusable && !self.isHiddenOrHasHiddenAncestor; }
- (BOOL)becomeFirstResponder {
  return nv::apple::notify_responder_focus([super becomeFirstResponder], self.nvFocusHost, self.nvNodeId, YES);
}
- (BOOL)resignFirstResponder {
  return nv::apple::notify_responder_focus([super resignFirstResponder], self.nvFocusHost, self.nvNodeId, NO);
}
- (nullable NSView *)_nvHitTest:(NSPoint)point outsetCandidate:(NSView *_Nullable *_Nonnull)outset {
  NSView *superview = self.superview;
  if (self.hidden || superview == nil) return nil;
  NSPoint mapped = point;
  if (!nv::apple::untransform_point_for_subview(self, point, &mapped)) return nil;
  const NSPoint local = [self convertPoint:mapped fromView:superview];
  const NSRect bounds = self.bounds;
  const BOOL inside = NSPointInRect(local, bounds);
  const bool clips = nv::apple::clips_overflow(self);
  if (!inside && clips) return nil;
  if (self.nvHasClipPath && !nv::apple::clip_path_contains_point(self.layer, local, bounds.size)) return nil;
  // `border_shape` gates children only when it clips them; overflowing children of a
  // `overflow: visible` shape (e.g. a badge in a cutout) stay hittable.
  const bool in_shape = !self.nvHasBoxShape || nv::apple::box_shape_contains_point(self.layer, local, bounds.size);
  if (clips && !in_shape) return nil;
  NSView *subOutset = nil;
  if (NSView *exact = nv::apple::hit_test_subviews(self, local, &subOutset)) return exact;
  const bool selfHittable = inside && in_shape && !self.nvVisibilityHidden && !self.nvPointerEventsNone;
  if (subOutset != nil) {
    if (selfHittable) return subOutset;
    if (*outset == nil) *outset = subOutset;
    return nil;
  }
  if (selfHittable) return self;
  if (!self.nvVisibilityHidden && !self.nvPointerEventsNone) {
    const nv::host::HitOutset ho{self.nvHitOutsetTop, self.nvHitOutsetRight,
                                 self.nvHitOutsetBottom, self.nvHitOutsetLeft};
    if (!ho.is_zero() &&
        ho.contains(static_cast<float>(local.x - bounds.origin.x), static_cast<float>(local.y - bounds.origin.y),
                    static_cast<float>(bounds.size.width), static_cast<float>(bounds.size.height))) {
      if (*outset == nil) *outset = self;
    }
  }
  return nil;
}
- (NSView *)hitTest:(NSPoint)point {
  NSView *outset = nil;
  if (NSView *exact = [self _nvHitTest:point outsetCandidate:&outset]) return exact;
  return outset;
}
#else
- (nullable UIView *)_nvHitTest:(CGPoint)point
                      withEvent:(nullable UIEvent *)event
                outsetCandidate:(UIView *_Nullable *_Nonnull)outset {
  if (!self.userInteractionEnabled || self.hidden || nv::apple::view_is_backface_culled(self)) return nil;
  const CGRect bounds = self.bounds;
  const BOOL inside = [self pointInside:point withEvent:event];
  const bool clips = nv::apple::clips_overflow(self);
  if (!inside && clips) return nil;
  if (self.nvHasClipPath && !nv::apple::clip_path_contains_point(self.layer, point, bounds.size)) return nil;
  const bool in_shape = !self.nvHasBoxShape || nv::apple::box_shape_contains_point(self.layer, point, bounds.size);
  if (clips && !in_shape) return nil;
  UIView *subOutset = nil;
  if (UIView *exact = nv::apple::hit_test_subviews(self, point, event, &subOutset)) return exact;
  const bool selfHittable = inside && in_shape && !self.nvVisibilityHidden && !self.nvPointerEventsNone;
  if (subOutset != nil) {
    if (selfHittable) return subOutset;
    if (*outset == nil) *outset = subOutset;
    return nil;
  }
  if (selfHittable) return self;
  if (!self.nvVisibilityHidden && !self.nvPointerEventsNone) {
    const nv::host::HitOutset ho{self.nvHitOutsetTop, self.nvHitOutsetRight,
                                 self.nvHitOutsetBottom, self.nvHitOutsetLeft};
    if (!ho.is_zero() &&
        ho.contains(static_cast<float>(point.x - bounds.origin.x), static_cast<float>(point.y - bounds.origin.y),
                    static_cast<float>(bounds.size.width), static_cast<float>(bounds.size.height))) {
      if (*outset == nil) *outset = self;
    }
  }
  return nil;
}
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
  UIView *outset = nil;
  if (UIView *exact = [self _nvHitTest:point withEvent:event outsetCandidate:&outset]) return exact;
  return outset;
}

/// Hardware-keyboard / tvOS focus engine and programmatic non-text focus restoration.
- (BOOL)canBecomeFocused {
  return self.nvFocusable;
}

- (BOOL)canBecomeFirstResponder {
  return self.nvFocusable;
}

- (BOOL)canPerformAction:(SEL)action withSender:(nullable id)sender {
  if (action == @selector(paste:) && self.nvFocusHost != nil && [self.nvFocusHost canAcceptPaste]) {
    UIPasteboard *pb = [UIPasteboard generalPasteboard];
    if (pb.hasStrings || pb.hasImages || pb.numberOfItems > 0) return YES;
  }
  return [super canPerformAction:action withSender:sender];
}

- (void)paste:(nullable id)sender {
  (void)sender;
  if (self.nvFocusHost != nil && [self.nvFocusHost forwardPasteFromPasteboardWithFlags:0u]) return;
}

- (void)didUpdateFocusInContext:(UIFocusUpdateContext *)context
       withAnimationCoordinator:(UIFocusAnimationCoordinator *)coordinator {
  [super didUpdateFocusInContext:context withAnimationCoordinator:coordinator];
  if (context.nextFocusedView == self && context.previouslyFocusedView != self) {
    (void)nv::apple::notify_responder_focus(YES, self.nvFocusHost, self.nvNodeId, YES);
  } else if (context.previouslyFocusedView == self && context.nextFocusedView != self) {
    (void)nv::apple::notify_responder_focus(YES, self.nvFocusHost, self.nvNodeId, NO);
  }
}
#endif
@end

namespace {
bool is_logical_ancestor_of(NvAppleBasePlatformView *_Nullable candidate,
                            NvAppleBasePlatformView *_Nullable descendant,
                            NvAppleBasePlatformView *_Nullable stopAt) {
  if (candidate == nil || descendant == nil || candidate == descendant) return false;
  NvAppleBasePlatformView *v = nv::apple::logical_parent_view(descendant) ?: descendant.superview;
  for (int hops = 0; v != nil && v != stopAt && hops < 512; ++hops) {
    if (v == candidate) return true;
    v = nv::apple::logical_parent_view(v) ?: v.superview;
  }
  return false;
}
}  // namespace

#if TARGET_OS_OSX
NvAppleBasePlatformView *_Nullable nv::apple::hit_test_subviews(
    NvAppleBasePlatformView *_Nonnull parent,
    NSPoint local,
    NvAppleBasePlatformView *_Nullable *_Nonnull outset) {
  for (NSView *sub in parent.subviews.reverseObjectEnumerator) {
    NSView *exact = nil;
    if ([sub isKindOfClass:[NvAppleContainerView class]]) {
      exact = [(NvAppleContainerView *)sub _nvHitTest:local outsetCandidate:outset];
    } else if ([sub respondsToSelector:@selector(_nvHitTest:outsetCandidate:)]) {
      exact = [(id)sub _nvHitTest:local outsetCandidate:outset];
    } else {
      NSPoint mapped = local;
      if (!nv::apple::untransform_point_for_subview(sub, local, &mapped)) continue;
      exact = [sub hitTest:mapped];
    }
    if (exact != nil) {
      // A CSS-promoted descendant's hit-outset still beats its own logical ancestor, matching
      // unpromoted child-over-parent hit-outset precedence.
      if (*outset != nil && is_logical_ancestor_of(exact, *outset, parent)) return *outset;
      return exact;
    }
  }
  return nil;
}
#else
NvAppleBasePlatformView *_Nullable nv::apple::hit_test_subviews(
    NvAppleBasePlatformView *_Nonnull parent,
    CGPoint local,
    UIEvent *_Nullable event,
    NvAppleBasePlatformView *_Nullable *_Nonnull outset) {
  for (UIView *sub in parent.subviews.reverseObjectEnumerator) {
    const CGPoint subPt = [parent convertPoint:local toView:sub];
    UIView *exact = nil;
    if ([sub isKindOfClass:[NvAppleContainerView class]]) {
      exact = [(NvAppleContainerView *)sub _nvHitTest:subPt withEvent:event outsetCandidate:outset];
    } else {
      exact = [sub hitTest:subPt withEvent:event];
    }
    if (exact != nil) {
      if (*outset != nil && is_logical_ancestor_of(exact, *outset, parent)) return *outset;
      return exact;
    }
  }
  return nil;
}
#endif

@implementation NvAppleComponentViewBase {
#if defined(NV_WITH_RN_FABRIC) && NV_WITH_RN_FABRIC
  CGFloat _nvFabricScale;
#endif
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
#else
    if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) {
      [self registerForTraitChanges:@[ [UITraitDisplayScale class] ]
                         withAction:@selector(_nvDisplayScaleDidChange)];
      [self registerForTraitChanges:@[ [UITraitPreferredContentSizeCategory class] ]
                         withAction:@selector(_nvContentSizeCategoryDidChange)];
    }
#endif
    _nvHost = [[NvAppleComponentHost alloc] initWithAdapter:self
                                                errorDomain:[self nvErrorDomain]
                                                  surfaceId:[self nvInitialSurfaceId]];
    if (NvGetInterfaceFn iface = [self defaultNvGetInterface]) {
      (void)[_nvHost attachInterface:iface surfaceId:_nvHost.surfaceId];
    }
  }
  return self;
}

- (NvAppleComponentHost *)nvHost { return _nvHost; }
- (NSString *)nvErrorDomain { return @"io.github.nativeview.apple"; }
- (uint32_t)nvInitialSurfaceId { return 1u; }
- (CGSize)nvDefaultSurfaceSize { return CGSizeMake(320.0, 240.0); }
- (nullable NvGetInterfaceFn)defaultNvGetInterface { return nullptr; }

- (CGFloat)nvCurrentDisplayScale {
#if TARGET_OS_OSX
  if (self.window != nil && self.window.backingScaleFactor > 0.0) return self.window.backingScaleFactor;
  if (NSScreen.mainScreen.backingScaleFactor > 0.0) return NSScreen.mainScreen.backingScaleFactor;
  return 2.0;
#else
  const CGFloat scale = self.traitCollection.displayScale;
  return scale > 0.0 ? scale : 2.0;
#endif
}

- (CGFloat)_nvEffectiveHeightForRawHeight:(CGFloat)rawHeight {
#if !TARGET_OS_OSX
  return _nvKeyboardResizeInset > 0.0 ? std::max<CGFloat>(1.0, rawHeight - _nvKeyboardResizeInset) : rawHeight;
#else
  return rawHeight;
#endif
}

- (BOOL)propagateBoundsToNvHost {
  CGSize size = self.bounds.size;
  if (size.width <= 0.0 || size.height <= 0.0) size = [self nvDefaultSurfaceSize];
#if defined(NV_WITH_RN_FABRIC) && NV_WITH_RN_FABRIC
  const CGFloat scale = _nvFabricScale > 0.0 ? _nvFabricScale : [self nvCurrentDisplayScale];
#else
  const CGFloat scale = [self nvCurrentDisplayScale];
#endif
  return [_nvHost updateSurfaceWidth:static_cast<float>(size.width)
                              height:static_cast<float>([self _nvEffectiveHeightForRawHeight:size.height])
                         scaleFactor:static_cast<float>(scale)];
}
#if !TARGET_OS_OSX
- (void)setNvKeyboardResizeInset:(CGFloat)inset {
  const CGFloat clamped = (std::isfinite(inset) && inset > 0.5) ? inset : 0.0;
  if (std::fabs(_nvKeyboardResizeInset - clamped) <= 0.01) return;
  _nvKeyboardResizeInset = clamped;
  (void)[self propagateBoundsToNvHost];
}
- (void)nvResetKeyboardResizeInsetSilently {
  _nvKeyboardResizeInset = 0.0;
}
#endif

#if TARGET_OS_OSX
- (void)setFrameSize:(NSSize)newSize {
  [super setFrameSize:newSize];
  [self propagateBoundsToNvHost];
}

- (void)viewDidChangeBackingProperties {
  [super viewDidChangeBackingProperties];
  const CGFloat scale = [self nvCurrentDisplayScale];
  if (self.layer != nil) self.layer.contentsScale = scale;
  [self propagateBoundsToNvHost];
}

- (void)viewWillMoveToWindow:(NSWindow *)window {
  [_nvHost _unbindWindowAppearance];
  [super viewWillMoveToWindow:window];
}

- (void)viewWillMoveToSuperview:(NSView *)parent {
  [_nvHost _unbindWindowAppearance];
  [super viewWillMoveToSuperview:parent];
}

- (void)viewDidMoveToSuperview {
  [super viewDidMoveToSuperview];
  if (self.superview) [_nvHost _bindWindowAppearance];
}

- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  if (self.window != nil) {
    [_nvHost _bindWindowAppearance];
    const CGFloat scale = [self nvCurrentDisplayScale];
    if (self.layer != nil) self.layer.contentsScale = scale;
    [self propagateBoundsToNvHost];
    [_nvHost settleFocusInWindow];
  }
}
#else
- (void)_nvDisplayScaleDidChange {
  const CGFloat scale = [self nvCurrentDisplayScale];
  self.contentScaleFactor = scale;
  [self propagateBoundsToNvHost];
}

- (void)_nvContentSizeCategoryDidChange {
  [_nvHost invalidateForDynamicTypeChange];
}

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
- (void)traitCollectionDidChange:(nullable UITraitCollection *)previousTraitCollection {
  [super traitCollectionDidChange:previousTraitCollection];
  if (@available(iOS 17.0, tvOS 17.0, visionOS 1.0, *)) return;
  if (previousTraitCollection == nil) return;
  if (previousTraitCollection.displayScale != self.traitCollection.displayScale) [self _nvDisplayScaleDidChange];
  if (![previousTraitCollection.preferredContentSizeCategory
          isEqualToString:self.traitCollection.preferredContentSizeCategory]) {
    [self _nvContentSizeCategoryDidChange];
  }
}
#pragma clang diagnostic pop

- (void)willMoveToSuperview:(UIView *)parent {
  [_nvHost _unbindWindowAppearance];
  [super willMoveToSuperview:parent];
}

- (void)didMoveToSuperview {
  [super didMoveToSuperview];
  if (self.superview) [_nvHost _bindWindowAppearance];
}

- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window == nil) [_nvHost _unbindWindowAppearance];
  else {
    [_nvHost _bindWindowAppearance];
    [self _nvDisplayScaleDidChange];
    [_nvHost settleFocusInWindow];
  }
}

- (void)layoutSubviews {
  [super layoutSubviews];
  [self propagateBoundsToNvHost];
}

- (BOOL)canPerformAction:(SEL)action withSender:(nullable id)sender {
  if (action == @selector(paste:) && _nvHost != nil && [_nvHost canAcceptPaste]) {
    UIPasteboard *pb = [UIPasteboard generalPasteboard];
    if (pb.hasStrings || pb.hasImages || pb.numberOfItems > 0) return YES;
  }
  return [super canPerformAction:action withSender:sender];
}

- (void)paste:(nullable id)sender {
  (void)sender;
  if (_nvHost != nil) (void)[_nvHost forwardPasteFromPasteboardWithFlags:0u];
}
#endif

- (uint32_t)nvSurfaceId { return _nvHost.surfaceId; }
- (uint32_t)nvNodeCount { return _nvHost.nodeCount; }
- (uint32_t)nvLastReconciledDirtyCount { return _nvHost.lastReconciledDirtyCount; }
- (uint32_t)nvLastReconciledRemovedCount { return _nvHost.lastReconciledRemovedCount; }
- (BOOL)isPaired { return _nvHost.isPaired; }
- (BOOL)isPairedConnected { return _nvHost.isPairedConnected; }
- (BOOL)hasReplayedFrame0 { return _nvHost.hasReplayedFrame0; }

- (void)setPendingInitialProps:(nullable NSDictionary<NSString *, id> *)props {
  [_nvHost setPendingInitialProps:props];
}

- (BOOL)attachNvInterface:(NvGetInterfaceFn)getInterface surfaceId:(uint32_t)surfaceId {
  [self propagateBoundsToNvHost];
  return [_nvHost attachInterface:getInterface surfaceId:surfaceId];
}

- (BOOL)attachNvSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId {
  return [self attachNvSymbol:symbol surfaceId:surfaceId error:nil];
}

- (BOOL)attachNvSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [self _nvMissingRuntimeError];
    return NO;
  }
  [self propagateBoundsToNvHost];
  return [_nvHost attachSymbol:symbol surfaceId:surfaceId error:error];
}

- (BOOL)loadNvDylibAtPath:(NSString *)dylibPath surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [NSError errorWithDomain:[self nvErrorDomain] code:3 userInfo:@{NSLocalizedDescriptionKey : @"libnv_runtime is not linked"}];
    return NO;
  }
  [self propagateBoundsToNvHost];
  return [_nvHost loadDylibAtPath:dylibPath surfaceId:surfaceId error:error];
}

- (BOOL)reloadNvDylibAtPath:(NSString *)dylibPath error:(NSError **)error {
  return [_nvHost reloadDylibAtPath:dylibPath error:error];
}

- (BOOL)connectPairedEndpoint:(NSString *)uri token:(NSString *)token surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  [self propagateBoundsToNvHost];
  return [_nvHost connectPairedEndpoint:uri token:token surfaceId:surfaceId error:error];
}

- (void)disconnectPaired { [_nvHost disconnectPaired]; }

- (void)teardownNvSession {
  self.onNvEvent = nil;
  self.onNvEventBytes = nil;
  self.onNvIntrinsicSizeInvalidated = nil;
  self.onUnconsumedEscape = nil;
  [_nvHost teardownSession];
}

- (NSError *)_nvMissingRuntimeError {
  return [NSError errorWithDomain:[self nvErrorDomain]
                             code:static_cast<NSInteger>(NV_RUNTIME_UNSUPPORTED)
                         userInfo:@{
                           NSLocalizedDescriptionKey : @"libnv_runtime is not linked",
                           NvAppleRuntimeStatusErrorKey : @(static_cast<NSInteger>(NV_RUNTIME_UNSUPPORTED)),
                         }];
}

- (BOOL)saveFrame0ToPath:(NSString *)path appBuildId:(uint64_t)appBuildId envHash:(uint64_t)envHash error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [self _nvMissingRuntimeError];
    return NO;
  }
  return [_nvHost saveFrame0ToPath:path appBuildId:appBuildId envHash:envHash error:error];
}

- (BOOL)bootFrame0FromPath:(NSString *)path appBuildId:(uint64_t)appBuildId envHash:(uint64_t)envHash error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [self _nvMissingRuntimeError];
    return NO;
  }
  [self propagateBoundsToNvHost];
  return [_nvHost bootFrame0FromPath:path appBuildId:appBuildId envHash:envHash error:error];
}

- (BOOL)bootFrame0FromBytes:(NSData *)envelope appBuildId:(uint64_t)appBuildId envHash:(uint64_t)envHash error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [self _nvMissingRuntimeError];
    return NO;
  }
  [self propagateBoundsToNvHost];
  return [_nvHost bootFrame0FromBytes:envelope appBuildId:appBuildId envHash:envHash error:error];
}

- (BOOL)applyPropsDictionary:(NSDictionary<NSString *, id> *)props { return [_nvHost applyPropsDictionary:props]; }
- (BOOL)applyNvPropsBytes:(NSData *)nvBinMapBytes { return [_nvHost applyPropsBytes:nvBinMapBytes]; }

- (void)dispatchNvCustomEvent:(NSString *)eventName payloadBytes:(nullable NSData *)payloadBytes {
  [_nvHost dispatchCustomEvent:eventName payloadBytes:payloadBytes onNodeId:0u flags:NV_EVENT_FLAG_NO_BUBBLE];
}

- (BOOL)measureNvSurfaceWithMinWidth:(CGFloat)minWidth
                           minHeight:(CGFloat)minHeight
                            maxWidth:(CGFloat)maxWidth
                           maxHeight:(CGFloat)maxHeight
                             outSize:(CGSize *)outSize {
  if (_nvHost == nil || outSize == nullptr) return NO;
  return [_nvHost measureSurfaceWithMinWidth:minWidth
                                   minHeight:minHeight
                                    maxWidth:maxWidth
                                   maxHeight:maxHeight
                                     outSize:outSize];
}

- (BOOL)measureNvSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight outSize:(CGSize *)outSize {
  if (_nvHost == nil || outSize == nullptr) return NO;
  return [_nvHost measureSurfaceWithMaxWidth:maxWidth maxHeight:maxHeight outSize:outSize];
}

- (CGSize)measureNvSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight {
  CGSize out = CGSizeZero;
  if ([self measureNvSurfaceWithMaxWidth:maxWidth maxHeight:maxHeight outSize:&out]) return out;
#if TARGET_OS_OSX
  return NSMakeSize(NSViewNoIntrinsicMetric, NSViewNoIntrinsicMetric);
#else
  return CGSizeMake(UIViewNoIntrinsicMetric, UIViewNoIntrinsicMetric);
#endif
}

- (void)renderNvFrame { [_nvHost renderFrame]; }
- (void)drainNvEmittedEvents { [_nvHost drainEmittedEvents]; }

- (void)simulatePressOnNodeId:(uint32_t)nodeId atPoint:(CGPoint)point {
  [_nvHost dispatchPressOnNodeId:nodeId x:static_cast<float>(point.x) y:static_cast<float>(point.y)];
}

- (nullable NvAppleBasePlatformView *)nativeViewForNodeId:(uint32_t)nodeId { return [_nvHost nativeViewForNodeId:nodeId]; }

- (void)registerTablePlugin:(std::shared_ptr<nv::apple::ComponentPlugin>)plugin {
  [_nvHost registerTablePlugin:std::move(plugin)];
}

- (void)registerLazyTablePlugin:(nv::apple::LazyPluginDescriptor)descriptor {
  [_nvHost registerLazyTablePlugin:descriptor];
}

- (void)handleNvEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  if (self.onNvEvent) self.onNvEvent(eventName, payload);
}

- (void)handleNvEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes {
  if (self.onNvEventBytes) self.onNvEventBytes(eventName, payloadBytes);
}

#if defined(NV_WITH_RN_FABRIC) && NV_WITH_RN_FABRIC
- (void)updateLayoutMetrics:(const facebook::react::LayoutMetrics &)layoutMetrics
           oldLayoutMetrics:(const facebook::react::LayoutMetrics &)oldLayoutMetrics {
  [super updateLayoutMetrics:layoutMetrics oldLayoutMetrics:oldLayoutMetrics];
  const auto &size = layoutMetrics.frame.size;
  _nvFabricScale = layoutMetrics.pointScaleFactor > 0.0 ? static_cast<CGFloat>(layoutMetrics.pointScaleFactor) : 0.0;
  [_nvHost updateSurfaceWidth:static_cast<float>(size.width)
                        height:static_cast<float>([self _nvEffectiveHeightForRawHeight:static_cast<CGFloat>(size.height)])
                   scaleFactor:static_cast<float>(layoutMetrics.pointScaleFactor)];
}

- (void)prepareForRecycle {
  [super prepareForRecycle];
  _nvFabricScale = 0.0;
#if !TARGET_OS_OSX
  _nvKeyboardResizeInset = 0.0;
#endif
  [_nvHost clearNativeNodeViews];
}
#endif

#pragma mark - NvAppleComponentViewAdapter (shared)

- (NvPlatformView *)nvHostRootView { return self; }

- (void)nvEmitEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  [self handleNvEvent:eventName payload:payload];
}

- (void)nvEmitEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes {
  [self handleNvEvent:eventName payloadBytes:payloadBytes];
}

- (BOOL)nvWantsEventPayloadDictionary {
  if (self.onNvEvent != nil) return YES;
  return [self methodForSelector:@selector(handleNvEvent:payload:)] !=
         [NvAppleComponentViewBase instanceMethodForSelector:@selector(handleNvEvent:payload:)];
}

- (BOOL)nvWantsEventPayloadBytes {
  if (self.onNvEventBytes != nil) return YES;
  return [self methodForSelector:@selector(handleNvEvent:payloadBytes:)] !=
         [NvAppleComponentViewBase instanceMethodForSelector:@selector(handleNvEvent:payloadBytes:)];
}

- (void)nvIntrinsicSizeDidInvalidate {
  [self invalidateIntrinsicContentSize];
  if (self.onNvIntrinsicSizeInvalidated != nil) {
    self.onNvIntrinsicSizeInvalidated();
  }
}

- (NvPlatformView *)nvCreateNativeViewForNode:(const nv::apple::NodeView &)node {
  (void)node;
  return [[NvPlatformView alloc] initWithFrame:CGRectZero];
}

- (void)nvUpdateNativeView:(NvPlatformView *)view forNode:(const nv::apple::NodeView &)node {
#if TARGET_OS_OSX
  view.wantsLayer = YES;
#endif
  view.hidden = node.style.display_none ? YES : NO;
  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    NvAppleContainerView *c = (NvAppleContainerView *)view;
    c.nvVisibilityHidden = !node.style.visible;
    c.nvPointerEventsNone = node.style.pointer_events_none;
    c.nvHasClipPath = !node.style.clip_path_bytes.empty() ? YES : NO;
    c.nvHasBoxShape = !node.style.border_shape_bytes.empty() ? YES : NO;
    c.nvHitOutsetTop = node.style.hit_outset.top;
    c.nvHitOutsetRight = node.style.hit_outset.right;
    c.nvHitOutsetBottom = node.style.hit_outset.bottom;
    c.nvHitOutsetLeft = node.style.hit_outset.left;
  }
  const bool paintsContent = node.kind == nv::apple::NodeKind::Text || [view isKindOfClass:[NvApplePaintHostView class]];
  nv::apple::apply_common_layer_style(view.layer, node.style, node.frame.size, paintsContent);
  nv::apple::apply_node_accessibility(view, node.kind, node.semantics);
}

@end