#import "MacFluidView.h"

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

@implementation NvMacSlider

- (BOOL)nvOwnsContinuousDrag {
  return self.enabled;
}

- (BOOL)acceptsFirstMouse:(NSEvent *)event {
  (void)event;
  return YES;
}

- (BOOL)becomeFirstResponder {
  return nv::apple::notify_responder_focus([super becomeFirstResponder], self.nvFocusHost, self.nvNodeId, YES);
}

- (BOOL)resignFirstResponder {
  return nv::apple::notify_responder_focus([super resignFirstResponder], self.nvFocusHost, self.nvNodeId, NO);
}

@end

@implementation NvMacFluidSliderView {
  BOOL _dragging;
  float _dragValue;
  float _activeT;
  float _targetActiveT;
  float _stretchPx;
  float _targetStretchPx;
  float _lastDispatchedStretch;
  NSTimer *_animTimer;
}

- (instancetype)initWithFrame:(NSRect)frameRect {
  if ((self = [super initWithFrame:frameRect])) {
    _minValue = 0.0f;
    _maxValue = 100.0f;
    _enabled = YES;
    self.wantsLayer = YES;
    self.layer.masksToBounds = NO;
    if (@available(macOS 14.0, *)) {
      self.clipsToBounds = NO;
    }
  }
  return self;
}

- (BOOL)_isDarkAppearance {
  NSAppearanceName match = [self.effectiveAppearance
      bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]];
  return [match isEqualToString:NSAppearanceNameDarkAqua];
}

- (void)viewDidChangeEffectiveAppearance {
  [super viewDidChangeEffectiveAppearance];
  [self setNeedsDisplay:YES];
}

- (void)setFrameSize:(NSSize)newSize {
  [super setFrameSize:newSize];
  [self _updateStretchTransform];
}

- (void)_updateStretchTransform {
  if (self.layer == nil) return;
  const NSRect b = self.bounds;
  const float len = static_cast<float>(_vertical ? b.size.height : b.size.width);
  CATransform3D t = CATransform3DIdentity;
  if (std::abs(_stretchPx) > 1e-3f && len > 0.0f) {
    const CGFloat cx = b.size.width * 0.5;
    const CGFloat cy = b.size.height * 0.5;
    const CGFloat scaleAlong = 1.0 + static_cast<CGFloat>(std::abs(_stretchPx)) / static_cast<CGFloat>(len);
    CGFloat tx = 0.0;
    CGFloat ty = 0.0;
    CGFloat sx = 1.0;
    CGFloat sy = 1.0;
    if (_vertical) {
      ty = static_cast<CGFloat>(_stretchPx) * 0.5;
      sy = scaleAlong;
    } else {
      const float signedShift = _rtl ? -_stretchPx : _stretchPx;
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
  _nvDelegate = nil;
  _nvFocusHost = nil;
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

- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  if (self.window == nil) {
    [self _cancelDragAndResetStretch];
    [self _stopTimer];
  }
}

- (float)currentStretchPx {
  return _stretchPx;
}

- (float)currentActiveT {
  return _activeT;
}

- (BOOL)nvOwnsContinuousDrag {
  return _enabled;
}

- (BOOL)acceptsFirstMouse:(NSEvent *)event {
  (void)event;
  return YES;
}

- (BOOL)acceptsFirstResponder {
  return _enabled && !_refusesFirstResponder;
}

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

- (void)setEnabled:(BOOL)enabled {
  if (_enabled == enabled) return;
  _enabled = enabled;
  if (!enabled) {
    [self _cancelDragAndResetStretch];
  }
  [self setNeedsDisplay:YES];
}

- (void)setValue:(float)value {
  if (std::abs(_value - value) <= 1e-6f) return;
  _value = value;
  [self setNeedsDisplay:YES];
}

- (void)_startTimerIfNeeded {
  if (_animTimer != nil) return;
  __weak typeof(self) weakSelf = self;
  _animTimer = [NSTimer scheduledTimerWithTimeInterval:kAnimIntervalSec
                                               repeats:YES
                                                 block:^(NSTimer *timer) {
                                                   NvMacFluidSliderView *strong = weakSelf;
                                                   if (strong == nil) {
                                                     [timer invalidate];
                                                     return;
                                                   }
                                                   [strong _tickAnimation];
                                                 }];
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
  [self.nvDelegate fluidSliderDidStretch:canonical];
}

- (void)_computePointer:(NSPoint)pt outValue:(float *)outVal outStretch:(float *)outStretch {
  const auto [lo, hi] = nv::slider::normalize_slider_bounds(_minValue, _maxValue);
  const float len = static_cast<float>(_vertical ? self.bounds.size.height : self.bounds.size.width);
  if (!(len > 0.0f) || hi <= lo) {
    *outVal = lo;
    *outStretch = 0.0f;
    return;
  }
  float rawPos = 0.0f;
  if (_vertical) {
    // AppKit default coordinates: y=0 at bottom (min), y=height at top (max), independent of RTL.
    rawPos = static_cast<float>(pt.y);
  } else {
    rawPos = _rtl ? (len - static_cast<float>(pt.x)) : static_cast<float>(pt.x);
  }
  float overscroll = 0.0f;
  if (rawPos < 0.0f) {
    overscroll = rawPos;
  } else if (rawPos > len) {
    overscroll = rawPos - len;
  }
  const float frac = std::clamp(rawPos / len, 0.0f, 1.0f);
  const double raw = static_cast<double>(lo) + static_cast<double>(frac) * (static_cast<double>(hi) - static_cast<double>(lo));
  *outVal = nv::slider::quantize_slider_ticks(static_cast<float>(raw), lo, hi, _stepValue, _tickCount, _snapToTicks != NO);
  *outStretch = nv::slider::rubber_band_stretch(overscroll);
}

- (void)mouseDown:(NSEvent *)event {
  if (!_enabled || _maxValue <= _minValue) return;
  if (self.acceptsFirstResponder && self.window != nil) {
    [self.window makeFirstResponder:self];
  }
  _dragging = YES;
  _targetActiveT = 1.0f;
  const NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
  float val = _value;
  float stretch = 0.0f;
  [self _computePointer:pt outValue:&val outStretch:&stretch];
  _dragValue = val;
  _stretchPx = stretch;
  _targetStretchPx = stretch;
  [self _updateStretchTransform];
  [self _startTimerIfNeeded];
  [self.nvDelegate fluidSliderDidChangeValue:val commit:NO];
  [self _emitStretchIfChanged:stretch];
  [self setNeedsDisplay:YES];
}

- (void)mouseDragged:(NSEvent *)event {
  if (!_dragging || !_enabled) return;
  const NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
  float val = _dragValue;
  float stretch = 0.0f;
  [self _computePointer:pt outValue:&val outStretch:&stretch];
  _dragValue = val;
  _stretchPx = stretch;
  _targetStretchPx = stretch;
  [self _updateStretchTransform];
  [self.nvDelegate fluidSliderDidChangeValue:val commit:NO];
  [self _emitStretchIfChanged:stretch];
  [self setNeedsDisplay:YES];
}

- (void)mouseUp:(NSEvent *)event {
  if (!_dragging) return;
  const NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
  float val = _dragValue;
  float stretch = 0.0f;
  if (_enabled) {
    [self _computePointer:pt outValue:&val outStretch:&stretch];
  }
  _dragging = NO;
  _targetActiveT = 0.0f;
  _targetStretchPx = 0.0f;
  if (_enabled) {
    [self.nvDelegate fluidSliderDidChangeValue:val commit:YES];
  }
  [self _emitStretchIfChanged:0.0f];
  [self _startTimerIfNeeded];
  [self setNeedsDisplay:YES];
}

- (void)_stepByDirection:(float)dir page:(BOOL)page {
  if (!_enabled) return;
  const auto [lo, hi] = nv::slider::normalize_slider_bounds(_minValue, _maxValue);
  const float span = hi - lo;
  if (!(span > 0.0f)) return;
  float delta = 0.0f;
  if (_snapToTicks && _tickCount >= 2) {
    delta = span / static_cast<float>(_tickCount - 1);
  } else if (std::isfinite(_stepValue) && _stepValue > 0.0f) {
    delta = _stepValue * (page ? 10.0f : 1.0f);
  } else {
    delta = span * (page ? 0.1f : 0.05f);
  }
  const float next = nv::slider::quantize_slider_ticks(_value + dir * delta, lo, hi, _stepValue, _tickCount,
                                                       _snapToTicks != NO);
  if (std::abs(next - _value) <= 1e-6f) return;
  [self.nvDelegate fluidSliderDidChangeValue:next commit:YES];
}

- (void)keyDown:(NSEvent *)event {
  if (!_enabled) {
    [super keyDown:event];
    return;
  }
  NSString *chars = event.charactersIgnoringModifiers;
  if (chars.length == 0) {
    [super keyDown:event];
    return;
  }
  const unichar ch = [chars characterAtIndex:0];
  const float horizDir = _rtl ? -1.0f : 1.0f;
  switch (ch) {
    case NSRightArrowFunctionKey:
      [self _stepByDirection:(_vertical ? 1.0f : horizDir) page:NO];
      return;
    case NSLeftArrowFunctionKey:
      [self _stepByDirection:(_vertical ? -1.0f : -horizDir) page:NO];
      return;
    case NSUpArrowFunctionKey:
      [self _stepByDirection:1.0f page:NO];
      return;
    case NSDownArrowFunctionKey:
      [self _stepByDirection:-1.0f page:NO];
      return;
    case NSPageUpFunctionKey:
      [self _stepByDirection:1.0f page:YES];
      return;
    case NSPageDownFunctionKey:
      [self _stepByDirection:-1.0f page:YES];
      return;
    case NSHomeFunctionKey: {
      const auto [lo, hi] = nv::slider::normalize_slider_bounds(_minValue, _maxValue);
      if (hi > lo) [self.nvDelegate fluidSliderDidChangeValue:lo commit:YES];
      return;
    }
    case NSEndFunctionKey: {
      const auto [lo, hi] = nv::slider::normalize_slider_bounds(_minValue, _maxValue);
      if (hi > lo) [self.nvDelegate fluidSliderDidChangeValue:hi commit:YES];
      return;
    }
    default:
      [super keyDown:event];
      return;
  }
}

- (void)drawRect:(NSRect)dirtyRect {
  (void)dirtyRect;
  const NSRect b = self.bounds;
  if (b.size.width <= 0.0 || b.size.height <= 0.0) return;

  const auto [lo, hi] = nv::slider::normalize_slider_bounds(_minValue, _maxValue);
  const float displayVal = _dragging ? _dragValue : _value;
  const float frac = nv::slider::slider_fraction(displayVal, lo, hi);
  const std::optional<float> optNeutral = _hasNeutralValue ? std::optional<float>(_neutralValue) : std::nullopt;
  const std::optional<float> neutralFrac = nv::slider::slider_neutral_fraction(optNeutral, lo, hi);
  const auto [spanStart, spanEnd] = nv::slider::slider_fill_span(frac, neutralFrac);

  const float limit = nv::slider::policy_fluid_stretch_limit_px();
  const float stretchRatio = limit > 0.0f ? (_stretchPx / limit) : 0.0f;
  const float rawThick = nv::slider::fluid_track_thickness(
      nv::slider::policy_fluid_rest_thickness_px(), nv::slider::policy_fluid_expanded_thickness_px(), _activeT,
      stretchRatio);
  const float crossBound = static_cast<float>(_vertical ? b.size.width : b.size.height);
  const float thick = std::min(rawThick, crossBound);
  const CGFloat radius = static_cast<CGFloat>(thick) * 0.5;

  NSRect trackRect = NSZeroRect;
  if (_vertical) {
    const CGFloat x = (b.size.width - thick) * 0.5;
    trackRect = NSMakeRect(x, 0.0, thick, std::max<CGFloat>(thick, b.size.height));
  } else {
    const CGFloat y = (b.size.height - thick) * 0.5;
    trackRect = NSMakeRect(0.0, y, std::max<CGFloat>(thick, b.size.width), thick);
  }

  NSGraphicsContext *gctx = [NSGraphicsContext currentContext];
  if (gctx == nil) return;
  [gctx saveGraphicsState];

  const BOOL isDark = [self _isDarkAppearance];
  NSBezierPath *capsule = [NSBezierPath bezierPathWithRoundedRect:trackRect xRadius:radius yRadius:radius];
  const float alphaScale = _enabled ? 1.0f : 0.5f;
  NSColor *trackColor = isDark
                            ? [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.22 * alphaScale]
                            : ns_color_from_rgba(nv::host::scale_rgba_alpha(nv::slider::policy_track_color(), alphaScale));
  [trackColor setFill];
  [capsule fill];

  [capsule addClip];

  NSColor *fillColor = nil;
  if (!_enabled) {
    fillColor = ns_color_from_rgba(nv::slider::policy_disabled_color());
  } else if (_tintColor != nil) {
    fillColor = _tintColor;
  } else {
    fillColor = ns_color_from_rgba(nv::slider::policy_fill_color());
  }

  if (spanEnd > spanStart) {
    NSRect fillRect = NSZeroRect;
    if (_vertical) {
      const CGFloat y0 = NSMinY(trackRect) + NSHeight(trackRect) * static_cast<CGFloat>(spanStart);
      const CGFloat y1 = NSMinY(trackRect) + NSHeight(trackRect) * static_cast<CGFloat>(spanEnd);
      fillRect = NSMakeRect(NSMinX(trackRect), y0, NSWidth(trackRect), std::max<CGFloat>(0.0, y1 - y0));
    } else if (_rtl) {
      const CGFloat x0 = NSMaxX(trackRect) - NSWidth(trackRect) * static_cast<CGFloat>(spanEnd);
      const CGFloat x1 = NSMaxX(trackRect) - NSWidth(trackRect) * static_cast<CGFloat>(spanStart);
      fillRect = NSMakeRect(x0, NSMinY(trackRect), std::max<CGFloat>(0.0, x1 - x0), NSHeight(trackRect));
    } else {
      const CGFloat x0 = NSMinX(trackRect) + NSWidth(trackRect) * static_cast<CGFloat>(spanStart);
      const CGFloat x1 = NSMinX(trackRect) + NSWidth(trackRect) * static_cast<CGFloat>(spanEnd);
      fillRect = NSMakeRect(x0, NSMinY(trackRect), std::max<CGFloat>(0.0, x1 - x0), NSHeight(trackRect));
    }
    [fillColor setFill];
    NSRectFillUsingOperation(fillRect, NSCompositingOperationSourceOver);
  }

  if (_tickCount >= 2) {
    const uint16_t visualTicks = std::min<uint16_t>(_tickCount, static_cast<uint16_t>(NV_SLIDER_MAX_RENDERED_TICKS));
    const CGFloat dotD = std::min<CGFloat>(static_cast<CGFloat>(nv::slider::policy_tick_diameter_px()), thick * 0.55);
    const CGFloat dotR = dotD * 0.5;
    const CGFloat inset = std::min<CGFloat>(radius, (_vertical ? NSHeight(trackRect) : NSWidth(trackRect)) * 0.25);
    const CGFloat usable = std::max<CGFloat>(0.0, (_vertical ? NSHeight(trackRect) : NSWidth(trackRect)) - inset * 2.0);
    NSColor *tickOnFill = [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.65];
    NSColor *tickOnTrack = isDark ? [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.42]
                                  : [NSColor colorWithSRGBRed:0.25 green:0.30 blue:0.38 alpha:0.45];
    for (uint16_t i = 0; i < visualTicks; ++i) {
      const float tf = nv::slider::slider_tick_fraction(i, visualTicks);
      const bool inFill = tf >= spanStart && tf <= spanEnd && spanEnd > spanStart;
      CGFloat cx = NSMidX(trackRect);
      CGFloat cy = NSMidY(trackRect);
      if (_vertical) {
        cy = NSMinY(trackRect) + inset + usable * static_cast<CGFloat>(tf);
      } else {
        const float eff = _rtl ? (1.0f - tf) : tf;
        cx = NSMinX(trackRect) + inset + usable * static_cast<CGFloat>(eff);
      }
      [(inFill ? tickOnFill : tickOnTrack) setFill];
      [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(cx - dotR, cy - dotR, dotD, dotD)] fill];
    }
  }

  [gctx restoreGraphicsState];
}

// MARK: - NSAccessibilitySlider

- (BOOL)isAccessibilityElement {
  return YES;
}

- (NSAccessibilityRole)accessibilityRole {
  return NSAccessibilitySliderRole;
}

- (nullable NSString *)accessibilityLabel {
  return [super accessibilityLabel];
}

- (nullable id)accessibilityValue {
  return [super accessibilityValue];
}

- (BOOL)accessibilityPerformIncrement {
  if (!_enabled) return NO;
  [self _stepByDirection:1.0f page:NO];
  return YES;
}

- (BOOL)accessibilityPerformDecrement {
  if (!_enabled) return NO;
  [self _stepByDirection:-1.0f page:NO];
  return YES;
}

@end
#endif
