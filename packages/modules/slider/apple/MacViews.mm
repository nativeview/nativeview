#import "MacViews.h"

#if TARGET_OS_OSX
#import <QuartzCore/QuartzCore.h>
#include <nv/slider/nv_slider_policy.generated.h>
#include <nv/slider/state.hpp>

#include <algorithm>
#include <cmath>
#include <optional>

namespace {

NSColor *ns_color_from_rgba(nv::host::Rgba c) {
  return [NSColor colorWithSRGBRed:static_cast<CGFloat>(c.r()) / 255.0
                             green:static_cast<CGFloat>(c.g()) / 255.0
                              blue:static_cast<CGFloat>(c.b()) / 255.0
                             alpha:static_cast<CGFloat>(c.a()) / 255.0];
}

constexpr double kAnimIntervalSec = 1.0 / 120.0;
constexpr float kAnimSpeed = 16.0f;

}  // namespace

@interface NvMacSlider ()
- (void)_fluidBeginDragWithStretch:(float)stretchPx;
- (void)_fluidContinueDragWithStretch:(float)stretchPx;
- (void)_fluidEndDrag;
- (float)_fluidActiveT;
- (float)_fluidStretchPx;
- (BOOL)_isDarkAppearance;
@end

@implementation NvMacSliderCell

- (CGFloat)knobThickness {
  if (self.fluid) return 0.0;
  return [super knobThickness];
}

- (void)drawKnob:(NSRect)knobRect {
  if (self.fluid) return;
  [super drawKnob:knobRect];
}

- (void)drawTickMarks {
  if (self.fluid) return;
  [super drawTickMarks];
}

- (NSRect)barRectFlipped:(BOOL)flipped {
  if (!self.fluid) {
    return [super barRectFlipped:flipped];
  }
  NSView *view = self.controlView;
  const NSRect b = view != nil ? view.bounds : NSZeroRect;
  if (b.size.width <= 0.0 || b.size.height <= 0.0) return NSZeroRect;

  NvMacSlider *slider = [view isKindOfClass:[NvMacSlider class]] ? (NvMacSlider *)view : nil;
  const float activeT = slider != nil ? [slider _fluidActiveT] : 0.0f;
  const float stretchPx = slider != nil ? [slider _fluidStretchPx] : 0.0f;
  const float limit = nv::slider::policy_fluid_stretch_limit_px();
  const float stretchRatio = limit > 0.0f ? (stretchPx / limit) : 0.0f;
  const float rawThick = nv::slider::fluid_track_thickness(
      nv::slider::policy_fluid_rest_thickness_px(), nv::slider::policy_fluid_expanded_thickness_px(), activeT,
      stretchRatio);
  const BOOL isVert = self.isVertical;
  const float crossBound = static_cast<float>(isVert ? b.size.width : b.size.height);
  const float thick = std::min(rawThick, crossBound);

  if (isVert) {
    const CGFloat x = (b.size.width - thick) * 0.5;
    return NSMakeRect(x, 0.0, thick, std::max<CGFloat>(thick, b.size.height));
  }
  const CGFloat y = (b.size.height - thick) * 0.5;
  return NSMakeRect(0.0, y, std::max<CGFloat>(thick, b.size.width), thick);
}

- (void)drawBarInside:(NSRect)rect flipped:(BOOL)flipped {
  if (!self.fluid) {
    [super drawBarInside:rect flipped:flipped];
    return;
  }
  if (rect.size.width <= 0.0 || rect.size.height <= 0.0) return;

  NSView *view = self.controlView;
  NvMacSlider *slider = [view isKindOfClass:[NvMacSlider class]] ? (NvMacSlider *)view : nil;
  const BOOL isVert = self.isVertical;
  const BOOL isDark = slider != nil ? [slider _isDarkAppearance] : NO;
  const BOOL isEnabled = self.enabled;
  const float lo = static_cast<float>(self.minValue);
  const float hi = static_cast<float>(self.maxValue);
  const auto [normLo, normHi] = nv::slider::normalize_slider_bounds(lo, hi);
  const float frac = nv::slider::slider_fraction(static_cast<float>(self.doubleValue), normLo, normHi);
  const std::optional<float> optNeutral = self.hasNeutralValue ? std::optional<float>(self.neutralValue) : std::nullopt;
  const std::optional<float> neutralFrac = nv::slider::slider_neutral_fraction(optNeutral, normLo, normHi);
  const auto [spanStart, spanEnd] = nv::slider::slider_fill_span(frac, neutralFrac);

  const CGFloat thick = isVert ? NSWidth(rect) : NSHeight(rect);
  const CGFloat radius = thick * 0.5;

  NSGraphicsContext *gctx = [NSGraphicsContext currentContext];
  if (gctx == nil) return;
  [gctx saveGraphicsState];

  NSBezierPath *capsule = [NSBezierPath bezierPathWithRoundedRect:rect xRadius:radius yRadius:radius];
  const float alphaScale = isEnabled ? 1.0f : 0.5f;
  NSColor *trackColor = isDark
                            ? [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.22 * alphaScale]
                            : ns_color_from_rgba(nv::host::scale_rgba_alpha(nv::slider::policy_track_color(), alphaScale));
  [trackColor setFill];
  [capsule fill];

  [capsule addClip];

  NSColor *fillColor = nil;
  if (!isEnabled) {
    fillColor = ns_color_from_rgba(nv::slider::policy_disabled_color());
  } else if (self.fluidTintColor != nil) {
    fillColor = self.fluidTintColor;
  } else {
    fillColor = ns_color_from_rgba(nv::slider::policy_fill_color());
  }

  if (spanEnd > spanStart) {
    NSRect fillRect = NSZeroRect;
    if (isVert) {
      if (flipped) {
        // Flipped view: y=0 at top (max), y=height at bottom (min).
        const CGFloat yTop = NSMaxY(rect) - NSHeight(rect) * static_cast<CGFloat>(spanEnd);
        const CGFloat yBot = NSMaxY(rect) - NSHeight(rect) * static_cast<CGFloat>(spanStart);
        fillRect = NSMakeRect(NSMinX(rect), yTop, NSWidth(rect), std::max<CGFloat>(0.0, yBot - yTop));
      } else {
        const CGFloat y0 = NSMinY(rect) + NSHeight(rect) * static_cast<CGFloat>(spanStart);
        const CGFloat y1 = NSMinY(rect) + NSHeight(rect) * static_cast<CGFloat>(spanEnd);
        fillRect = NSMakeRect(NSMinX(rect), y0, NSWidth(rect), std::max<CGFloat>(0.0, y1 - y0));
      }
    } else if (self.rtl) {
      const CGFloat x0 = NSMaxX(rect) - NSWidth(rect) * static_cast<CGFloat>(spanEnd);
      const CGFloat x1 = NSMaxX(rect) - NSWidth(rect) * static_cast<CGFloat>(spanStart);
      fillRect = NSMakeRect(x0, NSMinY(rect), std::max<CGFloat>(0.0, x1 - x0), NSHeight(rect));
    } else {
      const CGFloat x0 = NSMinX(rect) + NSWidth(rect) * static_cast<CGFloat>(spanStart);
      const CGFloat x1 = NSMinX(rect) + NSWidth(rect) * static_cast<CGFloat>(spanEnd);
      fillRect = NSMakeRect(x0, NSMinY(rect), std::max<CGFloat>(0.0, x1 - x0), NSHeight(rect));
    }
    [fillColor setFill];
    NSRectFillUsingOperation(fillRect, NSCompositingOperationSourceOver);
  }

  if (self.fluidTickCount >= 2) {
    const uint16_t visualTicks =
        std::min<uint16_t>(self.fluidTickCount, static_cast<uint16_t>(NV_SLIDER_MAX_RENDERED_TICKS));
    const CGFloat dotD = std::min<CGFloat>(static_cast<CGFloat>(nv::slider::policy_tick_diameter_px()), thick * 0.55);
    const CGFloat dotR = dotD * 0.5;
    const CGFloat mainLen = isVert ? NSHeight(rect) : NSWidth(rect);
    const CGFloat inset = std::min<CGFloat>(radius, mainLen * 0.25);
    const CGFloat usable = std::max<CGFloat>(0.0, mainLen - inset * 2.0);
    NSColor *tickOnFill = [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.65];
    NSColor *tickOnTrack = isDark ? [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.42]
                                  : [NSColor colorWithSRGBRed:0.25 green:0.30 blue:0.38 alpha:0.45];
    for (uint16_t i = 0; i < visualTicks; ++i) {
      const float tf = nv::slider::slider_tick_fraction(i, visualTicks);
      const bool inFill = tf >= spanStart && tf <= spanEnd && spanEnd > spanStart;
      CGFloat cx = NSMidX(rect);
      CGFloat cy = NSMidY(rect);
      if (isVert) {
        if (flipped) {
          cy = NSMaxY(rect) - inset - usable * static_cast<CGFloat>(tf);
        } else {
          cy = NSMinY(rect) + inset + usable * static_cast<CGFloat>(tf);
        }
      } else {
        const float eff = self.rtl ? (1.0f - tf) : tf;
        cx = NSMinX(rect) + inset + usable * static_cast<CGFloat>(eff);
      }
      [(inFill ? tickOnFill : tickOnTrack) setFill];
      [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(cx - dotR, cy - dotR, dotD, dotD)] fill];
    }
  }

  [gctx restoreGraphicsState];
}

- (void)_computeFluidPoint:(NSPoint)pt
                    inView:(NSView *)controlView
                  outValue:(float *)outVal
                outStretch:(float *)outStretch {
  const auto [lo, hi] =
      nv::slider::normalize_slider_bounds(static_cast<float>(self.minValue), static_cast<float>(self.maxValue));
  const NSRect b = controlView.bounds;
  const BOOL isVert = self.isVertical;
  const float len = static_cast<float>(isVert ? b.size.height : b.size.width);
  if (!(len > 0.0f) || hi <= lo) {
    *outVal = lo;
    *outStretch = 0.0f;
    return;
  }
  float rawPos = 0.0f;
  if (isVert) {
    rawPos = controlView.isFlipped ? (len - static_cast<float>(pt.y)) : static_cast<float>(pt.y);
  } else {
    rawPos = self.rtl ? (len - static_cast<float>(pt.x)) : static_cast<float>(pt.x);
  }
  float overscroll = 0.0f;
  if (rawPos < 0.0f) {
    overscroll = rawPos;
  } else if (rawPos > len) {
    overscroll = rawPos - len;
  }
  const float frac = std::clamp(rawPos / len, 0.0f, 1.0f);
  const double raw =
      static_cast<double>(lo) + static_cast<double>(frac) * (static_cast<double>(hi) - static_cast<double>(lo));
  *outVal = nv::slider::quantize_slider_ticks(static_cast<float>(raw), lo, hi, self.stepValue, self.fluidTickCount,
                                              self.fluidSnapToTicks != NO);
  *outStretch = nv::slider::rubber_band_stretch(overscroll);
}

- (BOOL)startTrackingAt:(NSPoint)startPoint inView:(NSView *)controlView {
  if (!self.fluid) {
    return [super startTrackingAt:startPoint inView:controlView];
  }
  if (!self.enabled || self.maxValue <= self.minValue) return NO;
  float val = static_cast<float>(self.doubleValue);
  float stretch = 0.0f;
  [self _computeFluidPoint:startPoint inView:controlView outValue:&val outStretch:&stretch];
  self.doubleValue = static_cast<double>(val);
  if ([controlView isKindOfClass:[NvMacSlider class]]) {
    [(NvMacSlider *)controlView _fluidBeginDragWithStretch:stretch];
  }
  return YES;
}

- (BOOL)continueTracking:(NSPoint)lastPoint at:(NSPoint)currentPoint inView:(NSView *)controlView {
  if (!self.fluid) {
    return [super continueTracking:lastPoint at:currentPoint inView:controlView];
  }
  if (!self.enabled) return NO;
  float val = static_cast<float>(self.doubleValue);
  float stretch = 0.0f;
  [self _computeFluidPoint:currentPoint inView:controlView outValue:&val outStretch:&stretch];
  self.doubleValue = static_cast<double>(val);
  if ([controlView isKindOfClass:[NvMacSlider class]]) {
    [(NvMacSlider *)controlView _fluidContinueDragWithStretch:stretch];
  }
  return YES;
}

- (void)stopTracking:(NSPoint)lastPoint at:(NSPoint)stopPoint inView:(NSView *)controlView mouseIsUp:(BOOL)flag {
  if (!self.fluid) {
    [super stopTracking:lastPoint at:stopPoint inView:controlView mouseIsUp:flag];
    return;
  }
  if (self.enabled) {
    float val = static_cast<float>(self.doubleValue);
    float stretch = 0.0f;
    [self _computeFluidPoint:stopPoint inView:controlView outValue:&val outStretch:&stretch];
    self.doubleValue = static_cast<double>(val);
  }
  if ([controlView isKindOfClass:[NvMacSlider class]]) {
    [(NvMacSlider *)controlView _fluidEndDrag];
  }
  if (flag && self.enabled && [controlView isKindOfClass:[NSControl class]]) {
    [(NSControl *)controlView sendAction:self.action to:self.target];
  }
}

@end

@implementation NvMacSlider {
  BOOL _dragging;
  float _activeT;
  float _targetActiveT;
  float _stretchPx;
  float _targetStretchPx;
  float _lastDispatchedStretch;
  NSTimer *_animTimer;
}

+ (Class)cellClass {
  return [NvMacSliderCell class];
}

- (instancetype)initWithFrame:(NSRect)frameRect {
  if ((self = [super initWithFrame:frameRect])) {
    if (![self.cell isKindOfClass:[NvMacSliderCell class]]) {
      self.cell = [[NvMacSliderCell alloc] init];
    }
    self.wantsLayer = YES;
    self.layer.masksToBounds = NO;
    if (@available(macOS 14.0, *)) {
      self.clipsToBounds = NO;
    }
  }
  return self;
}

- (nullable NvMacSliderCell *)_fluidCell {
  return [self.cell isKindOfClass:[NvMacSliderCell class]] ? (NvMacSliderCell *)self.cell : nil;
}

- (BOOL)wantsUpdateLayer {
  if (self.nvFluid) return NO;
  return [super wantsUpdateLayer];
}

- (BOOL)_isDarkAppearance {
  NSAppearanceName match = [self.effectiveAppearance
      bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]];
  return [match isEqualToString:NSAppearanceNameDarkAqua];
}

- (void)viewDidChangeEffectiveAppearance {
  [super viewDidChangeEffectiveAppearance];
  if (self.nvFluid) {
    [self setNeedsDisplay:YES];
  }
}

- (void)setFrameSize:(NSSize)newSize {
  [super setFrameSize:newSize];
  [self _updateStretchTransform];
}

- (void)dealloc {
  [self _stopTimer];
}

- (void)detach {
  [self _stopTimer];
  _dragging = NO;
  _activeT = 0.0f;
  _targetActiveT = 0.0f;
  _stretchPx = 0.0f;
  _targetStretchPx = 0.0f;
  [self _updateStretchTransform];
  [self _emitStretchIfChanged:0.0f];
  self.nvStretchDelegate = nil;
  self.nvFocusHost = nil;
  self.target = nil;
  self.action = nullptr;
}

- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  if (self.window == nil) {
    [self _cancelDragAndResetStretch];
    [self _stopTimer];
  }
}

- (void)setEnabled:(BOOL)enabled {
  const BOOL changed = (self.enabled != enabled);
  [super setEnabled:enabled];
  if (!enabled) {
    [self _cancelDragAndResetStretch];
  }
  if (changed && self.nvFluid) {
    [self setNeedsDisplay:YES];
  }
}

- (BOOL)nvFluid { return [self _fluidCell].fluid; }
- (void)setNvFluid:(BOOL)nvFluid {
  NvMacSliderCell *c = [self _fluidCell];
  if (c.fluid == nvFluid) return;
  c.fluid = nvFluid;
  if (!nvFluid) [self _cancelDragAndResetStretch];
  [self setNeedsDisplay:YES];
}

- (BOOL)nvRtl { return [self _fluidCell].rtl; }
- (void)setNvRtl:(BOOL)v { [self _fluidCell].rtl = v; }
- (float)nvStepValue { return [self _fluidCell].stepValue; }
- (void)setNvStepValue:(float)v { [self _fluidCell].stepValue = v; }
- (BOOL)nvHasNeutralValue { return [self _fluidCell].hasNeutralValue; }
- (void)setNvHasNeutralValue:(BOOL)v { [self _fluidCell].hasNeutralValue = v; }
- (float)nvNeutralValue { return [self _fluidCell].neutralValue; }
- (void)setNvNeutralValue:(float)v { [self _fluidCell].neutralValue = v; }
- (uint16_t)nvFluidTickCount { return [self _fluidCell].fluidTickCount; }
- (void)setNvFluidTickCount:(uint16_t)v { [self _fluidCell].fluidTickCount = v; }
- (BOOL)nvFluidSnapToTicks { return [self _fluidCell].fluidSnapToTicks; }
- (void)setNvFluidSnapToTicks:(BOOL)v { [self _fluidCell].fluidSnapToTicks = v; }
- (nullable NSColor *)nvFluidTintColor { return [self _fluidCell].fluidTintColor; }
- (void)setNvFluidTintColor:(nullable NSColor *)v { [self _fluidCell].fluidTintColor = v; }

- (float)currentStretchPx { return _stretchPx; }
- (float)currentActiveT { return _activeT; }
- (float)_fluidActiveT { return _activeT; }
- (float)_fluidStretchPx { return _stretchPx; }
- (BOOL)nvOwnsContinuousDrag { return self.enabled; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }

- (BOOL)becomeFirstResponder {
  return nv::apple::notify_responder_focus([super becomeFirstResponder], self.nvFocusHost, self.nvNodeId, YES);
}

- (BOOL)resignFirstResponder {
  const BOOL resigned = [super resignFirstResponder];
  if (resigned) {
    [self _cancelDragAndResetStretch];
  }
  return nv::apple::notify_responder_focus(resigned, self.nvFocusHost, self.nvNodeId, NO);
}

- (void)_updateStretchTransform {
  if (self.layer == nil) return;
  const NSRect b = self.bounds;
  const BOOL isVert = self.vertical;
  const float len = static_cast<float>(isVert ? b.size.height : b.size.width);
  CATransform3D t = CATransform3DIdentity;
  if (std::abs(_stretchPx) > 1e-3f && len > 0.0f) {
    const CGFloat cx = b.size.width * 0.5;
    const CGFloat cy = b.size.height * 0.5;
    const CGFloat scaleAlong = 1.0 + static_cast<CGFloat>(std::abs(_stretchPx)) / static_cast<CGFloat>(len);
    CGFloat tx = 0.0;
    CGFloat ty = 0.0;
    CGFloat sx = 1.0;
    CGFloat sy = 1.0;
    if (isVert) {
      const float signedY = self.layer.geometryFlipped ? -_stretchPx : _stretchPx;
      ty = static_cast<CGFloat>(signedY) * 0.5;
      sy = scaleAlong;
    } else {
      const float signedShift = self.nvRtl ? -_stretchPx : _stretchPx;
      tx = static_cast<CGFloat>(signedShift) * 0.5;
      sx = scaleAlong;
    }
    t = CATransform3DTranslate(t, cx + tx, cy + ty, 0.0);
    t = CATransform3DScale(t, sx, sy, 1.0);
    t = CATransform3DTranslate(t, -cx, -cy, 0.0);
  }
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  self.layer.masksToBounds = NO;
  self.layer.transform = t;
  [CATransaction commit];
}

- (void)_startTimerIfNeeded {
  if (_animTimer != nil) return;
  __weak typeof(self) weakSelf = self;
  _animTimer = [NSTimer timerWithTimeInterval:kAnimIntervalSec
                                      repeats:YES
                                        block:^(NSTimer *timer) {
                                          NvMacSlider *strong = weakSelf;
                                          if (strong == nil) {
                                            [timer invalidate];
                                            return;
                                          }
                                          [strong _tickAnimation];
                                        }];
  [[NSRunLoop mainRunLoop] addTimer:_animTimer forMode:NSRunLoopCommonModes];
}

- (void)_stopTimer {
  if (_animTimer != nil) {
    [_animTimer invalidate];
    _animTimer = nil;
  }
}

- (void)_tickAnimation {
  const float alpha = std::min(1.0f, static_cast<float>(kAnimIntervalSec) * kAnimSpeed);
  _activeT += (_targetActiveT - _activeT) * alpha;
  if (!_dragging) {
    _stretchPx += (_targetStretchPx - _stretchPx) * alpha;
  }
  const bool activeDone = std::abs(_targetActiveT - _activeT) < 0.005f;
  const bool stretchDone = _dragging || std::abs(_targetStretchPx - _stretchPx) < 0.05f;
  if (activeDone) _activeT = _targetActiveT;
  if (!_dragging && stretchDone) _stretchPx = _targetStretchPx;
  [self _updateStretchTransform];
  [self setNeedsDisplay:YES];
  if (activeDone && stretchDone) {
    [self _stopTimer];
  }
}

- (void)_emitStretchIfChanged:(float)stretchPx {
  const float canonical = (stretchPx == 0.0f) ? 0.0f : stretchPx;
  if (std::abs(canonical - _lastDispatchedStretch) <= 1e-4f &&
      !(canonical == 0.0f && _lastDispatchedStretch != 0.0f)) {
    return;
  }
  _lastDispatchedStretch = canonical;
  [self.nvStretchDelegate macSliderDidStretch:canonical];
}

- (void)_cancelDragAndResetStretch {
  const BOOL active = _dragging || _targetActiveT != 0.0f || _targetStretchPx != 0.0f || _stretchPx != 0.0f;
  _dragging = NO;
  _targetActiveT = 0.0f;
  _targetStretchPx = 0.0f;
  [self _emitStretchIfChanged:0.0f];
  if (active) {
    if (self.window != nil) {
      [self _startTimerIfNeeded];
    } else {
      _activeT = 0.0f;
      _stretchPx = 0.0f;
      [self _updateStretchTransform];
      [self _stopTimer];
    }
    [self setNeedsDisplay:YES];
  }
}

- (void)_fluidBeginDragWithStretch:(float)stretchPx {
  _dragging = YES;
  _targetActiveT = 1.0f;
  _stretchPx = stretchPx;
  _targetStretchPx = stretchPx;
  [self _updateStretchTransform];
  [self _startTimerIfNeeded];
  [self _emitStretchIfChanged:stretchPx];
  [self setNeedsDisplay:YES];
}

- (void)_fluidContinueDragWithStretch:(float)stretchPx {
  _stretchPx = stretchPx;
  _targetStretchPx = stretchPx;
  [self _updateStretchTransform];
  [self _emitStretchIfChanged:stretchPx];
  [self setNeedsDisplay:YES];
}

- (void)_fluidEndDrag {
  _dragging = NO;
  _targetActiveT = 0.0f;
  _targetStretchPx = 0.0f;
  [self _emitStretchIfChanged:0.0f];
  [self _startTimerIfNeeded];
  [self setNeedsDisplay:YES];
}

- (BOOL)_stepFluidByDirection:(float)dir page:(BOOL)page {
  if (!self.enabled) return NO;
  const auto [lo, hi] =
      nv::slider::normalize_slider_bounds(static_cast<float>(self.minValue), static_cast<float>(self.maxValue));
  const float span = hi - lo;
  if (!(span > 0.0f)) return NO;
  const float stepVal = self.nvStepValue;
  const uint16_t tickCount = self.nvFluidTickCount;
  const BOOL snapTicks = self.nvFluidSnapToTicks;
  float delta = 0.0f;
  if (snapTicks && tickCount >= 2) {
    delta = span / static_cast<float>(tickCount - 1);
  } else if (std::isfinite(stepVal) && stepVal > 0.0f) {
    delta = stepVal * (page ? 10.0f : 1.0f);
  } else {
    delta = span * (page ? 0.1f : 0.05f);
  }
  const float cur = static_cast<float>(self.doubleValue);
  const float next = nv::slider::quantize_slider_ticks(cur + dir * delta, lo, hi, stepVal, tickCount, snapTicks != NO);
  if (std::abs(next - cur) <= 1e-6f) return YES;
  self.doubleValue = static_cast<double>(next);
  [self sendAction:self.action to:self.target];
  [self setNeedsDisplay:YES];
  return YES;
}

- (BOOL)accessibilityPerformIncrement {
  if (!self.nvFluid) return [super accessibilityPerformIncrement];
  return [self _stepFluidByDirection:1.0f page:NO];
}

- (BOOL)accessibilityPerformDecrement {
  if (!self.nvFluid) return [super accessibilityPerformDecrement];
  return [self _stepFluidByDirection:-1.0f page:NO];
}

- (void)keyDown:(NSEvent *)event {
  if (!self.nvFluid || !self.enabled) {
    [super keyDown:event];
    return;
  }
  NSString *chars = event.charactersIgnoringModifiers;
  if (chars.length == 0) {
    [super keyDown:event];
    return;
  }
  const unichar ch = [chars characterAtIndex:0];
  const float horizDir = self.nvRtl ? -1.0f : 1.0f;
  switch (ch) {
    case NSRightArrowFunctionKey:
      [self _stepFluidByDirection:(self.vertical ? 1.0f : horizDir) page:NO];
      return;
    case NSLeftArrowFunctionKey:
      [self _stepFluidByDirection:(self.vertical ? -1.0f : -horizDir) page:NO];
      return;
    case NSUpArrowFunctionKey:
      [self _stepFluidByDirection:1.0f page:NO];
      return;
    case NSDownArrowFunctionKey:
      [self _stepFluidByDirection:-1.0f page:NO];
      return;
    case NSPageUpFunctionKey:
      [self _stepFluidByDirection:1.0f page:YES];
      return;
    case NSPageDownFunctionKey:
      [self _stepFluidByDirection:-1.0f page:YES];
      return;
    case NSHomeFunctionKey: {
      const auto [lo, hi] =
          nv::slider::normalize_slider_bounds(static_cast<float>(self.minValue), static_cast<float>(self.maxValue));
      if (hi > lo) {
        self.doubleValue = static_cast<double>(lo);
        [self sendAction:self.action to:self.target];
        [self setNeedsDisplay:YES];
      }
      return;
    }
    case NSEndFunctionKey: {
      const auto [lo, hi] =
          nv::slider::normalize_slider_bounds(static_cast<float>(self.minValue), static_cast<float>(self.maxValue));
      if (hi > lo) {
        self.doubleValue = static_cast<double>(hi);
        [self sendAction:self.action to:self.target];
        [self setNeedsDisplay:YES];
      }
      return;
    }
    default:
      [super keyDown:event];
      return;
  }
}

@end
#endif
