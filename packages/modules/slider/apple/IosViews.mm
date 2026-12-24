#import "IosViews.h"

#if !TARGET_OS_OSX && (TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION))
#include <nv/slider/state.hpp>

#include <algorithm>
#include <cmath>

@implementation NvIosSliderContainer

- (BOOL)nvOwnsContinuousDrag {
  return _slider.enabled;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _slider = [[NvIosSlider alloc] initWithFrame:self.bounds];
    _slider.continuous = YES;
    [self addSubview:_slider];
    self.isAccessibilityElement = NO;
    self.accessibilityElements = @[_slider];
  }
  return self;
}

- (void)setSemanticContentAttribute:(UISemanticContentAttribute)semanticContentAttribute {
  [super setSemanticContentAttribute:semanticContentAttribute];
  _slider.semanticContentAttribute =
      _nvVertical ? UISemanticContentAttributeForceLeftToRight : semanticContentAttribute;
  [_slider setNeedsLayout];
}

- (void)setNvVertical:(BOOL)nvVertical {
  if (_nvVertical == nvVertical) return;
  _nvVertical = nvVertical;
  _slider.semanticContentAttribute =
      nvVertical ? UISemanticContentAttributeForceLeftToRight : self.semanticContentAttribute;
  if (@available(iOS 17.0, tvOS 17.0, *)) {
    if (nvVertical) {
      _slider.traitOverrides.layoutDirection = UITraitEnvironmentLayoutDirectionLeftToRight;
    } else {
      [_slider.traitOverrides removeTrait:[UITraitLayoutDirection class]];
    }
  }
  [self setNeedsLayout];
  [self layoutIfNeeded];
}

- (void)layoutSubviews {
  [super layoutSubviews];
  if (_nvVertical) {
    _slider.transform = CGAffineTransformIdentity;
    _slider.bounds = CGRectMake(0.0, 0.0, self.bounds.size.height, self.bounds.size.width);
    _slider.center = CGPointMake(CGRectGetMidX(self.bounds), CGRectGetMidY(self.bounds));
    _slider.transform = CGAffineTransformMakeRotation(-M_PI_2);
  } else {
    if (!CGAffineTransformIsIdentity(_slider.transform)) {
      _slider.transform = CGAffineTransformIdentity;
    }
    _slider.frame = self.bounds;
  }
}

@end

@implementation NvIosSlider {
  UILongPressGestureRecognizer *_stretchGesture;
#if (defined(__IPHONE_OS_VERSION_MAX_ALLOWED) && __IPHONE_OS_VERSION_MAX_ALLOWED >= 260000) || \
    (defined(__VISION_OS_VERSION_MAX_ALLOWED) && __VISION_OS_VERSION_MAX_ALLOWED >= 260000)
  uint16_t _cachedTicks;
  BOOL _cachedSnap;
  BOOL _cachedHasNeutral;
  float _cachedNeutralFrac;
  BOOL _trackConfigInit;
#endif
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _stretchGesture = [[UILongPressGestureRecognizer alloc] initWithTarget:self action:@selector(_handleStretch:)];
    _stretchGesture.minimumPressDuration = 0.0;
    _stretchGesture.allowableMovement = CGFLOAT_MAX;
    _stretchGesture.cancelsTouchesInView = NO;
    _stretchGesture.delaysTouchesBegan = NO;
    _stretchGesture.delaysTouchesEnded = NO;
    _stretchGesture.delegate = self;
    _stretchGesture.enabled = NO;
    [self addGestureRecognizer:_stretchGesture];
  }
  return self;
}

- (void)detach {
  self.nvTarget = nil;
  if (_stretchGesture != nil) {
    _stretchGesture.delegate = nil;
    [self removeGestureRecognizer:_stretchGesture];
    _stretchGesture = nil;
  }
}

- (BOOL)gestureRecognizer:(UIGestureRecognizer *)gestureRecognizer
    shouldRecognizeSimultaneouslyWithGestureRecognizer:(UIGestureRecognizer *)other {
  (void)gestureRecognizer;
  (void)other;
  return YES;
}

- (void)_handleStretch:(UILongPressGestureRecognizer *)gr {
  if (!self.nvFluid || !self.enabled || self.bounds.size.width <= 0.0) {
    [self.nvTarget handleSliderStretch:0.0f];
    return;
  }
  if (gr.state == UIGestureRecognizerStateBegan || gr.state == UIGestureRecognizerStateChanged) {
    const CGPoint p = [gr locationInView:self];
    const float w = static_cast<float>(self.bounds.size.width);
    const BOOL rtl = (self.effectiveUserInterfaceLayoutDirection == UIUserInterfaceLayoutDirectionRightToLeft);
    const float rawPos = rtl ? (w - static_cast<float>(p.x)) : static_cast<float>(p.x);
    const float overscroll = rawPos < 0.0f ? rawPos : (rawPos > w ? rawPos - w : 0.0f);
    [self.nvTarget handleSliderStretch:nv::slider::rubber_band_stretch(overscroll)];
  } else if (gr.state == UIGestureRecognizerStateEnded || gr.state == UIGestureRecognizerStateCancelled ||
             gr.state == UIGestureRecognizerStateFailed) {
    [self.nvTarget handleSliderStretch:0.0f];
  }
}

- (void)applyFluid:(BOOL)fluid
         tickCount:(uint16_t)ticks
       snapToTicks:(BOOL)snap
        hasNeutral:(BOOL)hasNeutral
      neutralValue:(float)neutral
            minVal:(float)lo
            maxVal:(float)hi {
  self.nvFluid = fluid;
  _stretchGesture.enabled = fluid && self.enabled;
#if (defined(__IPHONE_OS_VERSION_MAX_ALLOWED) && __IPHONE_OS_VERSION_MAX_ALLOWED >= 260000) || \
    (defined(__VISION_OS_VERSION_MAX_ALLOWED) && __VISION_OS_VERSION_MAX_ALLOWED >= 260000)
  if (@available(iOS 26.0, visionOS 26.0, *)) {
    const UISliderStyle desiredStyle = fluid ? UISliderStyleThumbless : UISliderStyleDefault;
    if (self.sliderStyle != desiredStyle) {
      self.sliderStyle = desiredStyle;
    }
    const uint16_t visualTicks =
        ticks >= 2 ? std::min<uint16_t>(ticks, static_cast<uint16_t>(NV_SLIDER_MAX_RENDERED_TICKS)) : 0u;
    const BOOL allowsTickOnly =
        (visualTicks >= 2 && snap && ticks <= static_cast<uint16_t>(NV_SLIDER_MAX_RENDERED_TICKS)) ? YES : NO;
    const std::optional<float> neutralOpt = hasNeutral ? std::optional<float>(neutral) : std::nullopt;
    const std::optional<float> neutralFracOpt = nv::slider::slider_neutral_fraction(neutralOpt, lo, hi);
    const BOOL effectiveHasNeutral = neutralFracOpt.has_value() ? YES : NO;
    const float neutralFrac = neutralFracOpt.value_or(0.0f);
    const BOOL changed = !_trackConfigInit || _cachedTicks != visualTicks || _cachedSnap != allowsTickOnly ||
                         _cachedHasNeutral != effectiveHasNeutral ||
                         (effectiveHasNeutral && std::abs(_cachedNeutralFrac - neutralFrac) > 1e-6f);
    if (changed) {
      _trackConfigInit = YES;
      _cachedTicks = visualTicks;
      _cachedSnap = allowsTickOnly;
      _cachedHasNeutral = effectiveHasNeutral;
      _cachedNeutralFrac = neutralFrac;
      if (visualTicks >= 2 || effectiveHasNeutral) {
        UISliderTrackConfiguration *cfg =
            visualTicks >= 2 ? [UISliderTrackConfiguration configurationWithNumberOfTicks:static_cast<NSInteger>(visualTicks)]
                             : [UISliderTrackConfiguration configurationWithTicks:@[]];
        cfg.allowsTickValuesOnly = allowsTickOnly;
        cfg.neutralValue = neutralFrac;
        self.trackConfiguration = cfg;
      } else if (self.trackConfiguration != nil) {
        self.trackConfiguration = nil;
      }
    }
    return;
  }
#else
  (void)ticks;
  (void)snap;
  (void)hasNeutral;
  (void)neutral;
  (void)lo;
  (void)hi;
#endif
  static UIImage *s_clearThumb = nil;
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    UIGraphicsImageRenderer *r = [[UIGraphicsImageRenderer alloc] initWithSize:CGSizeMake(1.0, 1.0)];
    s_clearThumb = [r imageWithActions:^(UIGraphicsImageRendererContext *ctx) { (void)ctx; }];
  });
  [self setThumbImage:(fluid ? s_clearThumb : nil) forState:UIControlStateNormal];
}

- (BOOL)nvOwnsContinuousDrag {
  return self.enabled;
}

- (void)accessibilityIncrement {
  if (!self.enabled) return;
  [self.nvTarget handleSliderAccessibilityStep:1.0f fromSlider:self];
}

- (void)accessibilityDecrement {
  if (!self.enabled) return;
  [self.nvTarget handleSliderAccessibilityStep:-1.0f fromSlider:self];
}

@end
#endif
