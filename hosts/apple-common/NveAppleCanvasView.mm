#import "NveAppleCanvasView.h"
#import "NveAppleNodePress.h"
#import "nve_apple_cg_draw_core.h"

#include <cmath>
#include <cstring>
#include <vector>

namespace nve::apple {

using namespace nve::canvas;

static_assert(NVE_APPLE_CG_DRAW_LIST_MAX_OPS == kMaxDrawOps, "DrawList max ops parity");
static_assert(NVE_APPLE_CG_DRAW_LIST_MAX_POLYLINE_POINTS == kMaxPolylinePoints, "DrawList max polyline parity");
static_assert(NVE_APPLE_CG_DRAW_LIST_MAX_CLIP_DEPTH == kMaxClipDepth, "DrawList max clip depth parity");

DrawListDecodeResult render_draw_list_to_cgcontext(
    CGContextRef ctx,
    CGRect bounds,
    std::span<const uint8_t> bytes) noexcept {
  if (bytes.empty()) return DrawListDecodeResult{DrawListError::Ok, 0u, 0u};
  const DrawListDecodeResult check = validate_draw_list(bytes);
  if (!check.ok()) return check;
  (void)nve_apple_cg_draw_list_render_bytes(ctx, bounds, 0.0, bytes.data(), bytes.size());
  return check;
}

}  // namespace nve::apple

@implementation NveAppleCanvasView {
  std::vector<uint8_t> _drawList;
  uint64_t _redrawCount;
  CGFloat _lastBackingScale;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
#else
    self.opaque = NO;
    self.backgroundColor = UIColor.clearColor;
    self.contentMode = UIViewContentModeRedraw;
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[ [UITraitDisplayScale class] ]
                         withAction:@selector(_nveSyncBackingScale)];
    }
#endif
  }
  return self;
}

- (uint64_t)redrawCount { return _redrawCount; }
- (BOOL)hasDrawList { return !_drawList.empty(); }
- (nullable NSData *)drawListData {
  return _drawList.empty() ? nil : [NSData dataWithBytes:_drawList.data() length:_drawList.size()];
}

- (void)setDrawListBytes:(nullable NSData *)bytes {
  const uint8_t *src = bytes != nil && bytes.length > 0u ? static_cast<const uint8_t *>(bytes.bytes) : nullptr;
  const size_t len = bytes != nil ? bytes.length : 0u;
  if (len == _drawList.size() && (len == 0u || std::memcmp(src, _drawList.data(), len) == 0)) return;
  if (len == 0u) _drawList.clear();
  else _drawList.assign(src, src + len);
  [self nveScheduleRedraw];
}

- (void)nveScheduleRedraw {
  ++_redrawCount;
#if TARGET_OS_OSX
  [self setNeedsDisplay:YES];
#else
  [self setNeedsDisplay];
#endif
}

- (void)nvePaintBytes:(const uint8_t *)bytes
               length:(size_t)length
              context:(nullable CGContextRef)ctx
               bounds:(CGRect)bounds {
  (void)nve::apple::render_draw_list_to_cgcontext(ctx, bounds, std::span<const uint8_t>(bytes, length));
}

- (void)_nveApplyBackingScale:(CGFloat)scale {
  if (std::abs(_lastBackingScale - scale) > 1e-3) {
    _lastBackingScale = scale;
    if (!_drawList.empty()) [self nveScheduleRedraw];
  }
}

#if TARGET_OS_OSX
- (void)_nveSyncBackingScale {
  const CGFloat winScale = self.window != nil ? self.window.backingScaleFactor : 0.0;
  const CGFloat scale = winScale > 0.0 ? winScale : (NSScreen.mainScreen.backingScaleFactor > 0.0 ? NSScreen.mainScreen.backingScaleFactor : 2.0);
  if (self.layer != nil) self.layer.contentsScale = scale;
  [self _nveApplyBackingScale:scale];
}
- (void)viewDidChangeBackingProperties { [super viewDidChangeBackingProperties]; [self _nveSyncBackingScale]; }
- (void)viewDidMoveToWindow { [super viewDidMoveToWindow]; if (self.window != nil) [self _nveSyncBackingScale]; }
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point { return nve::apple::takes_node_presses(self) ? [super hitTest:point] : nil; }
- (void)drawRect:(NSRect)dirtyRect {
  (void)dirtyRect;
  if (_drawList.empty()) return;
  [self nvePaintBytes:_drawList.data() length:_drawList.size() context:NSGraphicsContext.currentContext.CGContext bounds:self.bounds];
}
#else
- (void)_nveSyncBackingScale {
  const CGFloat scale = self.traitCollection.displayScale > 0.0 ? self.traitCollection.displayScale : 2.0;
  self.contentScaleFactor = scale;
  [self _nveApplyBackingScale:scale];
}
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
- (void)traitCollectionDidChange:(nullable UITraitCollection *)previousTraitCollection {
  [super traitCollectionDidChange:previousTraitCollection];
  if (@available(iOS 17.0, *)) return;
  if (previousTraitCollection != nil && previousTraitCollection.displayScale != self.traitCollection.displayScale) {
    [self _nveSyncBackingScale];
  }
}
#pragma clang diagnostic pop
- (void)didMoveToWindow { [super didMoveToWindow]; if (self.window != nil) [self _nveSyncBackingScale]; }
- (void)drawRect:(CGRect)rect {
  (void)rect;
  if (_drawList.empty()) return;
  [self nvePaintBytes:_drawList.data() length:_drawList.size() context:UIGraphicsGetCurrentContext() bounds:self.bounds];
}
#endif

@end
