#import <nv/apple/paint_host_view.h>
#import <nv/apple/node_press.h>

#include <cmath>
#include <utility>

@interface NvApplePaintForegroundOverlayView : NvPlatformView
@property (nonatomic, weak, nullable) NvApplePaintHostView *paintHost;
@end

@interface NvApplePaintHostView ()
- (void)_nvDrawForegroundInContext:(nullable CGContextRef)ctx bounds:(CGRect)bounds;
@end

@implementation NvApplePaintForegroundOverlayView

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
    self.layerContentsRedrawPolicy = NSViewLayerContentsRedrawOnSetNeedsDisplay;
#else
    self.opaque = NO;
    self.backgroundColor = UIColor.clearColor;
    self.userInteractionEnabled = NO;
    self.contentMode = UIViewContentModeRedraw;
#endif
  }
  return self;
}

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point { (void)point; return nil; }
#endif

- (void)drawRect:(CGRect)rect {
  (void)rect;
#if TARGET_OS_OSX
  CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
#else
  CGContextRef ctx = UIGraphicsGetCurrentContext();
#endif
  [self.paintHost _nvDrawForegroundInContext:ctx bounds:self.bounds];
}

@end

@implementation NvApplePaintHostView {
  std::shared_ptr<nv::apple::PaintComponent> _component;
  uint32_t _paintNodeId;
  uint64_t _redrawCount;
  CGFloat _lastBackingScale;
  NvApplePaintForegroundOverlayView *_foregroundOverlay;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
    self.layerContentsRedrawPolicy = NSViewLayerContentsRedrawOnSetNeedsDisplay;
#else
    self.opaque = NO;
    self.backgroundColor = UIColor.clearColor;
    self.contentMode = UIViewContentModeRedraw;
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[ [UITraitDisplayScale class] ] withAction:@selector(_nvSyncBackingScale)];
    }
#endif
  }
  return self;
}

- (uint32_t)nvPaintNodeId { return _paintNodeId; }
- (uint64_t)redrawCount { return _redrawCount; }
- (BOOL)hasPaintPayload { return (_component && _component->has_payload(_paintNodeId)) ? YES : NO; }
- (size_t)paintPayloadLength { return _component ? _component->payload_byte_length(_paintNodeId) : 0u; }
- (BOOL)hasForegroundOverlay { return _foregroundOverlay != nil; }

- (void)setPaintComponent:(std::shared_ptr<nv::apple::PaintComponent>)component forNodeId:(uint32_t)nodeId {
  _component = std::move(component);
  _paintNodeId = nodeId;
  if (_component && _component->phase() == nv::apple::PaintPhase::Foreground) {
    if (_foregroundOverlay == nil) {
      _foregroundOverlay = [[NvApplePaintForegroundOverlayView alloc] initWithFrame:self.bounds];
      _foregroundOverlay.paintHost = self;
#if TARGET_OS_OSX
      _foregroundOverlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
#else
      _foregroundOverlay.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
#endif
      [super addSubview:_foregroundOverlay];
    }
    [self nvPromoteForegroundOverlay];
  } else if (_foregroundOverlay != nil) {
    [_foregroundOverlay removeFromSuperview];
    _foregroundOverlay = nil;
  }
}

- (void)nvPromoteForegroundOverlay {
  if (_foregroundOverlay == nil) return;
  _foregroundOverlay.frame = self.bounds;
  if (self.subviews.lastObject == _foregroundOverlay) return;
#if TARGET_OS_OSX
  [super addSubview:_foregroundOverlay positioned:NSWindowAbove relativeTo:nil];
#else
  [self bringSubviewToFront:_foregroundOverlay];
#endif
}

- (void)nvScheduleRedraw {
  ++_redrawCount;
#if TARGET_OS_OSX
  [self setNeedsDisplay:YES];
  [_foregroundOverlay setNeedsDisplay:YES];
#else
  [self setNeedsDisplay];
  [_foregroundOverlay setNeedsDisplay];
#endif
}

- (void)_nvDrawForegroundInContext:(nullable CGContextRef)ctx bounds:(CGRect)bounds {
  if (_component && _component->phase() == nv::apple::PaintPhase::Foreground) {
    const CGFloat radius = self.layer != nil ? self.layer.cornerRadius : 0.0;
    _component->paint(nv::apple::PaintContext{_paintNodeId, ctx, bounds, radius, nv::apple::PaintPhase::Foreground});
  }
}

- (void)didAddSubview:(NvPlatformView *)subview {
  [super didAddSubview:subview];
  if (_foregroundOverlay != nil && subview != _foregroundOverlay) [self nvPromoteForegroundOverlay];
}

- (void)drawRect:(CGRect)rect {
  (void)rect;
  if (!_component || _component->phase() != nv::apple::PaintPhase::BeforeBorders) return;
#if TARGET_OS_OSX
  CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
#else
  CGContextRef ctx = UIGraphicsGetCurrentContext();
#endif
  const CGFloat radius = self.layer != nil ? self.layer.cornerRadius : 0.0;
  _component->paint(nv::apple::PaintContext{_paintNodeId, ctx, self.bounds, radius, nv::apple::PaintPhase::BeforeBorders});
}

- (void)_nvSyncBackingScale {
#if TARGET_OS_OSX
  const CGFloat winScale = self.window != nil ? self.window.backingScaleFactor : 0.0;
  const CGFloat scale = winScale > 0.0 ? winScale : (NSScreen.mainScreen.backingScaleFactor > 0.0 ? NSScreen.mainScreen.backingScaleFactor : 2.0);
  if (self.layer != nil) self.layer.contentsScale = scale;
  if (_foregroundOverlay.layer != nil) _foregroundOverlay.layer.contentsScale = scale;
#else
  const CGFloat scale = self.traitCollection.displayScale > 0.0 ? self.traitCollection.displayScale : 2.0;
  self.contentScaleFactor = scale;
  _foregroundOverlay.contentScaleFactor = scale;
#endif
  if (std::abs(_lastBackingScale - scale) > 1e-3) {
    _lastBackingScale = scale;
    if (self.hasPaintPayload) [self nvScheduleRedraw];
  }
}

#if TARGET_OS_OSX
- (BOOL)wantsUpdateLayer { return NO; }
- (void)viewDidChangeBackingProperties { [super viewDidChangeBackingProperties]; [self _nvSyncBackingScale]; }
- (void)viewDidMoveToWindow { [super viewDidMoveToWindow]; if (self.window != nil) [self _nvSyncBackingScale]; }
- (void)setFrameSize:(NSSize)newSize { [super setFrameSize:newSize]; _foregroundOverlay.frame = self.bounds; }
- (void)layout { [super layout]; [self nvPromoteForegroundOverlay]; }
- (void)addSubview:(NSView *)view positioned:(NSWindowOrderingMode)place relativeTo:(nullable NSView *)otherView {
  [super addSubview:view positioned:place relativeTo:otherView];
  if (_foregroundOverlay != nil && view != _foregroundOverlay) [self nvPromoteForegroundOverlay];
}
- (NSView *)hitTest:(NSPoint)point {
  NSView *hit = [super hitTest:point];
  return (hit == self && !nv::apple::takes_node_presses(self)) ? nil : hit;
}
#else
- (void)didMoveToWindow { [super didMoveToWindow]; if (self.window != nil) [self _nvSyncBackingScale]; }
- (void)layoutSubviews { [super layoutSubviews]; [self nvPromoteForegroundOverlay]; }
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
  UIView *hit = [super hitTest:point withEvent:event];
  return (hit == self && !nv::apple::takes_node_presses(self)) ? nil : hit;
}
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
- (void)traitCollectionDidChange:(nullable UITraitCollection *)prev {
  [super traitCollectionDidChange:prev];
  if (@available(iOS 17.0, *)) return;
  if (prev != nil && prev.displayScale != self.traitCollection.displayScale) [self _nvSyncBackingScale];
}
#pragma clang diagnostic pop
#endif

@end
