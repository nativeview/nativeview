#import "NveAppleComponentViewBase.h"
#import "NveAppleComponentHost.h"
#import "NveAppleNodePress.h"

#include <nve/generated/nve_scene_facts.generated.hpp>

#include <cmath>

/// The generated close-request key `Escape` ([INV:close-request-single-path]: never spelled here).
static NSString *NveEscapeKey() {
  static NSString *const key = nve::host::apple::nsstring_from_utf8_or_empty(nve::host::CLOSE_KEY_ESCAPE);
  return key;
}

@implementation NveAppleNodePressRecognizer
@end

@implementation NveAppleImageView
#if TARGET_OS_OSX
- (NSView *)hitTest:(NSPoint)point {
  return nve::apple::takes_node_presses(self) ? [super hitTest:point] : nil;
}
#endif
@end

@implementation NveAppleContainerView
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
  if (!inside && nve::apple::clips_overflow(self)) return nil;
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
  if (!inside && nve::apple::clips_overflow(self)) return nil;
  for (UIView *sub in self.subviews.reverseObjectEnumerator) {
    if (UIView *hit = [sub hitTest:[self convertPoint:point toView:sub] withEvent:event]) return hit;
  }
  return inside ? self : nil;
}
#endif
@end

namespace nve::apple {

void update_image_view(NveAppleImageView *view, NvePlatformImage *image, ImageResizeMode fit, float border_radius) {
  if (view.image != image) view.image = image;
  apply_image_resize_mode(view, fit, border_radius);
}

}  // namespace nve::apple

@implementation NveAppleComponentViewBase {
  NveAppleComponentHost *_nveHost;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
#else
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[ [UITraitDisplayScale class] ]
                         withAction:@selector(_nveDisplayScaleDidChange)];
    }
#endif
    _nveHost = [[NveAppleComponentHost alloc] initWithAdapter:self errorDomain:[self nveErrorDomain]];
    if (NveGetInterfaceFn iface = [self defaultNveGetInterface]) {
      (void)[_nveHost attachInterface:iface surfaceId:_nveHost.surfaceId];
    }
  }
  return self;
}

- (NveAppleComponentHost *)nveHost { return _nveHost; }
- (NSString *)nveErrorDomain { return @"dev.nve.apple"; }
- (CGSize)nveDefaultSurfaceSize { return CGSizeMake(320.0, 240.0); }
- (nullable NveGetInterfaceFn)defaultNveGetInterface { return nullptr; }

- (CGFloat)nveCurrentDisplayScale {
#if TARGET_OS_OSX
  if (self.window != nil && self.window.backingScaleFactor > 0.0) return self.window.backingScaleFactor;
  if (NSScreen.mainScreen.backingScaleFactor > 0.0) return NSScreen.mainScreen.backingScaleFactor;
  return 2.0;
#else
  const CGFloat scale = self.traitCollection.displayScale;
  return scale > 0.0 ? scale : 2.0;
#endif
}

- (void)propagateBoundsToNveHost {
  CGSize size = self.bounds.size;
  if (size.width <= 0.0 || size.height <= 0.0) size = [self nveDefaultSurfaceSize];
  [_nveHost updateSurfaceWidth:static_cast<float>(size.width)
                        height:static_cast<float>(size.height)
                   scaleFactor:static_cast<float>([self nveCurrentDisplayScale])];
}

#if TARGET_OS_OSX
- (void)setFrameSize:(NSSize)newSize {
  [super setFrameSize:newSize];
  [self propagateBoundsToNveHost];
}

- (void)viewDidChangeBackingProperties {
  [super viewDidChangeBackingProperties];
  const CGFloat scale = [self nveCurrentDisplayScale];
  if (self.layer != nil) self.layer.contentsScale = scale;
  [self propagateBoundsToNveHost];
}

- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  if (self.window != nil) {
    const CGFloat scale = [self nveCurrentDisplayScale];
    if (self.layer != nil) self.layer.contentsScale = scale;
    [self propagateBoundsToNveHost];
  }
}

/// Escape: its DOWN, repeats and UP are forwarded to the runtime as plain keys to the focused node
/// (the runtime closes the topmost escapable overlay); the press is consumed iff an open overlay
/// owned the close request at its first DOWN, otherwise it keeps its AppKit meaning.
static constexpr unsigned short kEscapeKeyCode = 53u;  // kVK_Escape

- (void)keyDown:(NSEvent *)event {
  if (event.keyCode == kEscapeKeyCode) {
    if (![_nveHost forwardCloseKey:NveEscapeKey() down:YES repeat:event.ARepeat]) {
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
  if (event.keyCode == kEscapeKeyCode && [_nveHost forwardCloseKey:NveEscapeKey() down:NO repeat:NO]) return;
  [super keyUp:event];
}

/// `cancelOperation:` without an Escape key event (Cmd-. or a responder-chain action): one whole press.
- (void)cancelOperation:(id)sender {
  if (![_nveHost forwardCloseKeyPress:NveEscapeKey()]) {
    if (self.onUnconsumedEscape != nil) {
      self.onUnconsumedEscape();
    } else {
      [super cancelOperation:sender];
    }
  }
}
#else
- (void)_nveDisplayScaleDidChange {
  const CGFloat scale = [self nveCurrentDisplayScale];
  self.contentScaleFactor = scale;
  [self propagateBoundsToNveHost];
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
    [self _nveDisplayScaleDidChange];
  }
}
#pragma clang diagnostic pop

- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window != nil) {
    [self _nveDisplayScaleDidChange];
  }
}

- (void)layoutSubviews {
  [super layoutSubviews];
  [self propagateBoundsToNveHost];
}

/// Hardware Escape: DOWN on `pressesBegan`, UP on `pressesEnded` / `pressesCancelled`, forwarded as
/// plain keys to the focused node; consumed iff an open overlay owned the close request at the DOWN.
- (BOOL)_nveForwardEscapeIn:(NSSet<UIPress *> *)presses down:(BOOL)down {
  if (@available(iOS 13.4, *)) {
    for (UIPress *press in presses) {
      if (press.key != nil && press.key.keyCode == UIKeyboardHIDUsageKeyboardEscape) {
        return [_nveHost forwardCloseKey:NveEscapeKey() down:down repeat:NO];
      }
    }
  }
  return NO;
}

- (void)pressesBegan:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (![self _nveForwardEscapeIn:presses down:YES]) [super pressesBegan:presses withEvent:event];
}

- (void)pressesEnded:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (![self _nveForwardEscapeIn:presses down:NO]) [super pressesEnded:presses withEvent:event];
}

- (void)pressesCancelled:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (![self _nveForwardEscapeIn:presses down:NO]) [super pressesCancelled:presses withEvent:event];
}
#endif

- (uint32_t)nveSurfaceId { return _nveHost.surfaceId; }
- (uint32_t)nveNodeCount { return _nveHost.nodeCount; }
- (uint32_t)nveLastReconciledDirtyCount { return _nveHost.lastReconciledDirtyCount; }
- (uint32_t)nveLastReconciledRemovedCount { return _nveHost.lastReconciledRemovedCount; }
- (BOOL)isPaired { return _nveHost.isPaired; }
- (BOOL)isPairedConnected { return _nveHost.isPairedConnected; }
- (BOOL)hasReplayedFrame0 { return _nveHost.hasReplayedFrame0; }

- (BOOL)attachNveInterface:(NveGetInterfaceFn)getInterface surfaceId:(uint32_t)surfaceId {
  [self propagateBoundsToNveHost];
  return [_nveHost attachInterface:getInterface surfaceId:surfaceId];
}

- (BOOL)attachNveSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId {
  return [self attachNveSymbol:symbol surfaceId:surfaceId error:nil];
}

- (BOOL)attachNveSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  if (_nveHost == nil) {
    if (error) *error = [self _nveMissingRuntimeError];
    return NO;
  }
  [self propagateBoundsToNveHost];
  return [_nveHost attachSymbol:symbol surfaceId:surfaceId error:error];
}

- (BOOL)loadNveDylibAtPath:(NSString *)dylibPath surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  if (_nveHost == nil) {
    if (error) *error = [NSError errorWithDomain:[self nveErrorDomain] code:3 userInfo:@{NSLocalizedDescriptionKey : @"libnve_runtime is not linked"}];
    return NO;
  }
  [self propagateBoundsToNveHost];
  return [_nveHost loadDylibAtPath:dylibPath surfaceId:surfaceId error:error];
}

- (BOOL)reloadNveDylibAtPath:(NSString *)dylibPath error:(NSError **)error {
  return [_nveHost reloadDylibAtPath:dylibPath error:error];
}

- (BOOL)connectPairedEndpoint:(NSString *)uri token:(NSString *)token surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  [self propagateBoundsToNveHost];
  return [_nveHost connectPairedEndpoint:uri token:token surfaceId:surfaceId error:error];
}

- (void)disconnectPaired { [_nveHost disconnectPaired]; }

- (void)teardownNveSession {
  self.onNveEvent = nil;
  self.onNveEventBytes = nil;
  self.onNveIntrinsicSizeInvalidated = nil;
  self.onUnconsumedEscape = nil;
  [_nveHost teardownSession];
}

- (NSError *)_nveMissingRuntimeError {
  return [NSError errorWithDomain:[self nveErrorDomain]
                             code:static_cast<NSInteger>(NVE_RUNTIME_UNSUPPORTED)
                         userInfo:@{
                           NSLocalizedDescriptionKey : @"libnve_runtime is not linked",
                           NveAppleRuntimeStatusErrorKey : @(static_cast<NSInteger>(NVE_RUNTIME_UNSUPPORTED)),
                         }];
}

- (BOOL)saveFrame0ToPath:(NSString *)path appBuildId:(uint64_t)appBuildId envHash:(uint64_t)envHash error:(NSError **)error {
  if (_nveHost == nil) {
    if (error) *error = [self _nveMissingRuntimeError];
    return NO;
  }
  return [_nveHost saveFrame0ToPath:path appBuildId:appBuildId envHash:envHash error:error];
}

- (BOOL)bootFrame0FromPath:(NSString *)path appBuildId:(uint64_t)appBuildId envHash:(uint64_t)envHash error:(NSError **)error {
  if (_nveHost == nil) {
    if (error) *error = [self _nveMissingRuntimeError];
    return NO;
  }
  [self propagateBoundsToNveHost];
  return [_nveHost bootFrame0FromPath:path appBuildId:appBuildId envHash:envHash error:error];
}

- (BOOL)bootFrame0FromBytes:(NSData *)envelope appBuildId:(uint64_t)appBuildId envHash:(uint64_t)envHash error:(NSError **)error {
  if (_nveHost == nil) {
    if (error) *error = [self _nveMissingRuntimeError];
    return NO;
  }
  [self propagateBoundsToNveHost];
  return [_nveHost bootFrame0FromBytes:envelope appBuildId:appBuildId envHash:envHash error:error];
}

- (BOOL)applyPropsDictionary:(NSDictionary<NSString *, id> *)props { return [_nveHost applyPropsDictionary:props]; }
- (BOOL)applyNvePropsBytes:(NSData *)nveBinMapBytes { return [_nveHost applyPropsBytes:nveBinMapBytes]; }

- (void)dispatchNveCustomEvent:(NSString *)eventName payloadBytes:(nullable NSData *)payloadBytes {
  [_nveHost dispatchCustomEvent:eventName payloadBytes:payloadBytes onNodeId:0u flags:NVE_EVENT_FLAG_NO_BUBBLE];
}

- (BOOL)measureNveSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight outSize:(CGSize *)outSize {
  if (_nveHost == nil || outSize == nullptr) return NO;
  return [_nveHost measureSurfaceWithMaxWidth:maxWidth maxHeight:maxHeight outSize:outSize];
}

- (CGSize)measureNveSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight {
  CGSize out = CGSizeZero;
  if ([self measureNveSurfaceWithMaxWidth:maxWidth maxHeight:maxHeight outSize:&out]) return out;
#if TARGET_OS_OSX
  return NSMakeSize(NSViewNoIntrinsicMetric, NSViewNoIntrinsicMetric);
#else
  return CGSizeMake(UIViewNoIntrinsicMetric, UIViewNoIntrinsicMetric);
#endif
}

- (void)renderNveFrame { [_nveHost renderFrame]; }
- (void)drainNveEmittedEvents { [_nveHost drainEmittedEvents]; }

- (void)simulatePressOnNodeId:(uint32_t)nodeId atPoint:(CGPoint)point {
  [_nveHost dispatchPressOnNodeId:nodeId x:static_cast<float>(point.x) y:static_cast<float>(point.y)];
}

- (nullable NveAppleBasePlatformView *)nativeViewForNodeId:(uint32_t)nodeId { return [_nveHost nativeViewForNodeId:nodeId]; }

- (void)registerTablePlugin:(std::shared_ptr<nve::apple::ComponentPlugin>)plugin {
  [_nveHost registerTablePlugin:std::move(plugin)];
}

- (void)handleNveEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  if (self.onNveEvent) self.onNveEvent(eventName, payload);
}

- (void)handleNveEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes {
  if (self.onNveEventBytes) self.onNveEventBytes(eventName, payloadBytes);
}

#if defined(NVE_WITH_RN_FABRIC) && NVE_WITH_RN_FABRIC
- (void)updateLayoutMetrics:(const facebook::react::LayoutMetrics &)layoutMetrics
           oldLayoutMetrics:(const facebook::react::LayoutMetrics &)oldLayoutMetrics {
  [super updateLayoutMetrics:layoutMetrics oldLayoutMetrics:oldLayoutMetrics];
  const auto &size = layoutMetrics.frame.size;
  [_nveHost updateSurfaceWidth:static_cast<float>(size.width)
                        height:static_cast<float>(size.height)
                   scaleFactor:static_cast<float>(layoutMetrics.pointScaleFactor)];
}

- (void)prepareForRecycle {
  [super prepareForRecycle];
  [_nveHost clearNativeNodeViews];
}
#endif

#pragma mark - NveAppleComponentViewAdapter (shared)

- (NvePlatformView *)nveHostRootView { return self; }

- (void)nveEmitEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  [self handleNveEvent:eventName payload:payload];
}

- (void)nveEmitEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes {
  [self handleNveEvent:eventName payloadBytes:payloadBytes];
}

- (BOOL)nveWantsEventPayloadDictionary {
  if (self.onNveEvent != nil) return YES;
  return [self methodForSelector:@selector(handleNveEvent:payload:)] !=
         [NveAppleComponentViewBase instanceMethodForSelector:@selector(handleNveEvent:payload:)];
}

- (BOOL)nveWantsEventPayloadBytes {
  if (self.onNveEventBytes != nil) return YES;
  return [self methodForSelector:@selector(handleNveEvent:payloadBytes:)] !=
         [NveAppleComponentViewBase instanceMethodForSelector:@selector(handleNveEvent:payloadBytes:)];
}

- (void)nveIntrinsicSizeDidInvalidate {
  [self invalidateIntrinsicContentSize];
  if (self.onNveIntrinsicSizeInvalidated != nil) {
    self.onNveIntrinsicSizeInvalidated();
  }
}

- (NvePlatformView *)nveCreateNativeViewForNode:(const nve::apple::NodeView &)node {
  (void)node;
  return [[NvePlatformView alloc] initWithFrame:CGRectZero];
}

- (void)nveUpdateNativeView:(NvePlatformView *)view forNode:(const nve::apple::NodeView &)node image:(id)image {
  (void)image;
#if TARGET_OS_OSX
  view.wantsLayer = YES;
#endif
  nve::apple::apply_common_layer_style(view.layer, node.style, node.frame.size);
  nve::apple::apply_node_accessibility(view, node.kind, node.semantics);
}

@end