#import "NvAppleComponentViewBase.h"
#import "NvAppleComponentHost.h"
#import "NvAppleNodePress.h"

#include <nv/generated/nv_scene_facts.generated.hpp>

#include <cmath>

/// The generated close-request key `Escape` ([INV:close-request-single-path]: never spelled here).
static NSString *NvEscapeKey() {
  static NSString *const key = nv::host::apple::nsstring_from_utf8_or_empty(nv::host::CLOSE_KEY_ESCAPE);
  return key;
}

@implementation NvAppleNodePressRecognizer
@end

@implementation NvAppleContainerView
#if TARGET_OS_OSX
- (BOOL)isFlipped {
  return YES;
}

- (BOOL)acceptsFirstMouse:(NSEvent *)event {
  (void)event;
  return YES;
}

- (NSView *)hitTest:(NSPoint)point {
  NSView *superview = self.superview;
  if (self.hidden || superview == nil) return nil;
  const BOOL inside = NSPointInRect(point, self.frame);  // both in the superview's coordinates
  if (!inside && nv::apple::clips_overflow(self)) return nil;
  const NSPoint local = [self convertPoint:point fromView:superview];
  for (NSView *sub in self.subviews.reverseObjectEnumerator) {
    if (NSView *hit = [sub hitTest:local]) return hit;
  }
  return inside ? self : nil;
}
#else
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
  if (!self.userInteractionEnabled || self.hidden || self.alpha < 0.01) return nil;
  const BOOL inside = [self pointInside:point withEvent:event];
  if (!inside && nv::apple::clips_overflow(self)) return nil;
  for (UIView *sub in self.subviews.reverseObjectEnumerator) {
    if (UIView *hit = [sub hitTest:[self convertPoint:point toView:sub] withEvent:event]) return hit;
  }
  return inside ? self : nil;
}
#endif
@end

@implementation NvAppleComponentViewBase {
  NvAppleComponentHost *_nvHost;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
#else
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[ [UITraitDisplayScale class] ]
                         withAction:@selector(_nvDisplayScaleDidChange)];
    }
#endif
    _nvHost = [[NvAppleComponentHost alloc] initWithAdapter:self errorDomain:[self nvErrorDomain]];
    if (NvGetInterfaceFn iface = [self defaultNvGetInterface]) {
      (void)[_nvHost attachInterface:iface surfaceId:_nvHost.surfaceId];
    }
  }
  return self;
}

- (NvAppleComponentHost *)nvHost { return _nvHost; }
- (NSString *)nvErrorDomain { return @"io.github.nativeview.apple"; }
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

- (void)propagateBoundsToNvHost {
  CGSize size = self.bounds.size;
  if (size.width <= 0.0 || size.height <= 0.0) size = [self nvDefaultSurfaceSize];
  [_nvHost updateSurfaceWidth:static_cast<float>(size.width)
                        height:static_cast<float>(size.height)
                   scaleFactor:static_cast<float>([self nvCurrentDisplayScale])];
}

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

- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  if (self.window != nil) {
    const CGFloat scale = [self nvCurrentDisplayScale];
    if (self.layer != nil) self.layer.contentsScale = scale;
    [self propagateBoundsToNvHost];
  }
}

/// Escape: its DOWN, repeats and UP are forwarded to the runtime as plain keys to the focused node
/// (the runtime closes the topmost escapable overlay); the press is consumed iff an open overlay
/// owned the close request at its first DOWN, otherwise it keeps its AppKit meaning.
static constexpr unsigned short kEscapeKeyCode = 53u;  // kVK_Escape

- (void)keyDown:(NSEvent *)event {
  if (event.keyCode == kEscapeKeyCode) {
    if (![_nvHost forwardCloseKey:NvEscapeKey() down:YES repeat:event.ARepeat]) {
      if (self.onUnconsumedEscape != nil) {
        self.onUnconsumedEscape();
      } else {
        [super cancelOperation:self];
      }
    }
    return;
  }
  [super keyDown:event];
}

- (void)keyUp:(NSEvent *)event {
  if (event.keyCode == kEscapeKeyCode && [_nvHost forwardCloseKey:NvEscapeKey() down:NO repeat:NO]) return;
  [super keyUp:event];
}

/// `cancelOperation:` without an Escape key event (Cmd-. or a responder-chain action): one whole press.
- (void)cancelOperation:(id)sender {
  if (![_nvHost forwardCloseKeyPress:NvEscapeKey()]) {
    if (self.onUnconsumedEscape != nil) {
      self.onUnconsumedEscape();
    } else {
      [super cancelOperation:sender];
    }
  }
}
#else
- (void)_nvDisplayScaleDidChange {
  const CGFloat scale = [self nvCurrentDisplayScale];
  self.contentScaleFactor = scale;
  [self propagateBoundsToNvHost];
}

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
- (void)traitCollectionDidChange:(nullable UITraitCollection *)previousTraitCollection {
  [super traitCollectionDidChange:previousTraitCollection];
  if (@available(iOS 17.0, *)) {
    return;
  }
  if (previousTraitCollection != nil &&
      previousTraitCollection.displayScale != self.traitCollection.displayScale) {
    [self _nvDisplayScaleDidChange];
  }
}
#pragma clang diagnostic pop

- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window != nil) {
    [self _nvDisplayScaleDidChange];
  }
}

- (void)layoutSubviews {
  [super layoutSubviews];
  [self propagateBoundsToNvHost];
}

/// Hardware Escape: DOWN on `pressesBegan`, UP on `pressesEnded` / `pressesCancelled`, forwarded as
/// plain keys to the focused node; consumed iff an open overlay owned the close request at the DOWN.
- (BOOL)_nvForwardEscapeIn:(NSSet<UIPress *> *)presses down:(BOOL)down {
  if (@available(iOS 13.4, *)) {
    for (UIPress *press in presses) {
      if (press.key != nil && press.key.keyCode == UIKeyboardHIDUsageKeyboardEscape) {
        return [_nvHost forwardCloseKey:NvEscapeKey() down:down repeat:NO];
      }
    }
  }
  return NO;
}

- (void)pressesBegan:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (![self _nvForwardEscapeIn:presses down:YES]) [super pressesBegan:presses withEvent:event];
}

- (void)pressesEnded:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (![self _nvForwardEscapeIn:presses down:NO]) [super pressesEnded:presses withEvent:event];
}

- (void)pressesCancelled:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (![self _nvForwardEscapeIn:presses down:NO]) [super pressesCancelled:presses withEvent:event];
}
#endif

- (uint32_t)nvSurfaceId { return _nvHost.surfaceId; }
- (uint32_t)nvNodeCount { return _nvHost.nodeCount; }
- (uint32_t)nvLastReconciledDirtyCount { return _nvHost.lastReconciledDirtyCount; }
- (uint32_t)nvLastReconciledRemovedCount { return _nvHost.lastReconciledRemovedCount; }
- (BOOL)isPaired { return _nvHost.isPaired; }
- (BOOL)isPairedConnected { return _nvHost.isPairedConnected; }
- (BOOL)hasReplayedFrame0 { return _nvHost.hasReplayedFrame0; }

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
  [_nvHost updateSurfaceWidth:static_cast<float>(size.width)
                        height:static_cast<float>(size.height)
                   scaleFactor:static_cast<float>(layoutMetrics.pointScaleFactor)];
}

- (void)prepareForRecycle {
  [super prepareForRecycle];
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
  nv::apple::apply_common_layer_style(view.layer, node.style, node.frame.size);
  nv::apple::apply_node_accessibility(view, node.kind, node.semantics);
}

@end