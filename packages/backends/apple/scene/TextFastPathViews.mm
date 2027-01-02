#import <nv/apple/text_fast_path.h>
#import <nv/apple/text_layout.h>

#include <cmath>

namespace {

constexpr CGFloat kMaxMonochromeRasterDimPx = 4096.0;

CGColorSpaceRef nv_monochrome_gray_space(void) {
  static CGColorSpaceRef space = NULL;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    space = CGColorSpaceCreateWithName(kCGColorSpaceGenericGrayGamma2_2);
    if (space == NULL) space = CGColorSpaceCreateDeviceGray();
  });
  return space;
}

}  // namespace

@implementation NvAppleSingleLineEntry { CTLineRef _line; }
- (instancetype)initWithLine:(CTLineRef)line visibleWidth:(CGFloat)vw ascent:(CGFloat)asc descent:(CGFloat)desc
                     leading:(CGFloat)lead lineHeight:(CGFloat)lh baselineOffset:(CGFloat)bo
                 flushFactor:(CGFloat)ff hasColorGlyphs:(BOOL)cg {
  if ((self = [super init])) {
    _line = line != nullptr ? (CTLineRef)CFRetain(line) : nullptr;
    _visibleWidth = vw; _ascent = asc; _descent = desc; _leading = lead;
    _lineHeight = lh; _baselineOffset = bo; _flushFactor = ff; _hasColorGlyphs = cg;
  }
  return self;
}
- (void)dealloc { if (_line != nullptr) CFRelease(_line); }
- (CTLineRef)line { return _line; }
@end

bool nv_apple_text_is_monochrome_eligible(uint32_t rgba, bool has_color_glyphs) {
  if (has_color_glyphs) return false;
  const uint32_t r = rgba & 0xFFu, g = (rgba >> 8u) & 0xFFu, b = (rgba >> 16u) & 0xFFu;
  return r == g && g == b;
}

CGImageRef _Nullable nv_apple_rasterize_monochrome_text(NvAppleSingleLineEntry *entry, CGSize size, CGFloat scale,
                                                        uint32_t rgba, CGFloat draw_x, CGFloat draw_baseline_y) {
  if (entry == nil || entry.line == nullptr || !nv_apple_text_is_monochrome_eligible(rgba, entry.hasColorGlyphs)) return NULL;
  if (!std::isfinite(size.width) || !std::isfinite(size.height) || size.width <= 0.0 || size.height <= 0.0) return NULL;
  const CGFloat s = (std::isfinite(scale) && scale > 0.0) ? scale : 1.0;
  const CGFloat pxW = std::ceil(size.width * s), pxH = std::ceil(size.height * s);
  if (pxW <= 0.0 || pxH <= 0.0 || pxW > kMaxMonochromeRasterDimPx || pxH > kMaxMonochromeRasterDimPx) return NULL;
  const size_t w = static_cast<size_t>(pxW), h = static_cast<size_t>(pxH);
  const size_t bpr = ((w * 2u) + 15u) & ~static_cast<size_t>(15u);
  CGColorSpaceRef graySpace = nv_monochrome_gray_space();
  if (graySpace == NULL) return NULL;
  CGContextRef ctx = CGBitmapContextCreate(
      NULL, w, h, 8u, bpr, graySpace,
      static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) | static_cast<uint32_t>(kCGBitmapByteOrderDefault));
  if (ctx == NULL) return NULL;
  CGContextTranslateCTM(ctx, 0.0, static_cast<CGFloat>(h));
  CGContextScaleCTM(ctx, s, -s);
  CGContextSetAllowsAntialiasing(ctx, true);
  CGContextSetShouldAntialias(ctx, true);
  CGContextSetShouldSmoothFonts(ctx, false);
  const CGFloat gray = static_cast<CGFloat>(rgba & 0xFFu) / 255.0;
  const CGFloat alpha = static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0;
  CGContextSetGrayFillColor(ctx, gray, alpha);
  CGContextSetTextMatrix(ctx, CGAffineTransformMakeScale(1.0, -1.0));
  CGContextSetTextPosition(ctx, draw_x, draw_baseline_y);
  CTLineDraw(entry.line, ctx);
  CGImageRef img = CGBitmapContextCreateImage(ctx);
  CGContextRelease(ctx);
  return img;
}

bool nv_apple_selectable_text_should_teardown(bool is_first_responder, size_t selected_length,
                                              size_t active_touches, bool has_began_or_changed_gesture,
                                              uint64_t scheduled_generation, uint64_t current_generation) {
  return scheduled_generation == current_generation && !is_first_responder &&
         selected_length == 0u && active_touches == 0u && !has_began_or_changed_gesture;
}

#if !TARGET_OS_OSX && !TARGET_OS_WATCH

#include <algorithm>

namespace {

CGFloat nv_view_screen_scale(UIView *view) {
  if (@available(iOS 13.0, tvOS 13.0, *)) {
    const CGFloat s = view.window.windowScene.screen.scale;
    if (s > 0.0) return s;
  }
  return view.contentScaleFactor > 0.0 ? view.contentScaleFactor : 1.0;
}

void nv_sync_layer_contents_scale(UIView *view, BOOL invalidateIfChanged) {
  const CGFloat s = nv_view_screen_scale(view);
  if (view.layer.contentsScale != s) {
    view.layer.contentsScale = s;
    if (invalidateIfChanged) [view.layer setNeedsDisplay];
  }
}

}  // namespace

@implementation NvIosLabelView
+ (Class)layerClass { return [NvAppleFastTextLayer class]; }

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    self.opaque = NO;
    self.backgroundColor = UIColor.clearColor;
    self.isAccessibilityElement = YES;
    self.accessibilityTraits = UIAccessibilityTraitStaticText;
    nv_sync_layer_contents_scale(self, NO);
  }
  return self;
}

- (NvAppleFastTextLayer *)_fastLayer { return (NvAppleFastTextLayer *)self.layer; }
- (nullable NSAttributedString *)attributedText { return self._fastLayer.nvAttributedText; }
- (void)setAttributedText:(nullable NSAttributedString *)t { self._fastLayer.nvAttributedText = t; }
- (nullable NSString *)text { return self._fastLayer.nvAttributedText.string; }
- (void)setText:(nullable NSString *)t {
  self._fastLayer.nvAttributedText = t != nil ? [[NSAttributedString alloc] initWithString:t] : nil;
}
- (nullable NSString *)accessibilityLabel { return [super accessibilityLabel] ?: self.text; }
- (void)setNvContentBox:(CGRect)b { self._fastLayer.nvContentBox = b; }
- (void)setNvMaxLines:(uint32_t)m {
  if (_nvMaxLines != m) { _nvMaxLines = m; self._fastLayer.nvMaxLines = m; }
}
- (void)setNvNoWrap:(BOOL)n {
  if (_nvNoWrap != n) { _nvNoWrap = n; self._fastLayer.nvNoWrap = n; }
}

- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window != nil) nv_sync_layer_contents_scale(self, YES);
}

- (void)layoutSubviews {
  [super layoutSubviews];
  nv_sync_layer_contents_scale(self, YES);
}

- (void)nvResetForRecycle {
  _nvMaxLines = 0u;
  _nvNoWrap = NO;
  [self._fastLayer nvReset];
}
@end

@implementation NvIosSelectableTextView {
  UITextView *_textView;
  // A layout manager does not keep its storage or its delegate alive.
  NSTextStorage *_storage;
  NvCssLineBaselines *_baselines;
  CGRect _nvContentBox;
  BOOL _nvHasContentBox;
  BOOL _savedIsA11yElement;
  uint64_t _teardownGeneration;
}

+ (Class)layerClass { return [NvAppleFastTextLayer class]; }

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    self.opaque = NO;
    self.backgroundColor = UIColor.clearColor;
    self.isAccessibilityElement = YES;
    _savedIsA11yElement = YES;
    self.accessibilityTraits = UIAccessibilityTraitStaticText;
    _nvLineBreakMode = NSLineBreakByWordWrapping;
    nv_sync_layer_contents_scale(self, NO);
  }
  return self;
}

- (NvAppleFastTextLayer *)_fastLayer { return (NvAppleFastTextLayer *)self.layer; }
- (nullable UITextView *)nvMaterializedTextView { return _textView; }
- (nullable NSAttributedString *)attributedText { return self._fastLayer.nvAttributedText; }
- (nullable NSString *)accessibilityLabel { return [super accessibilityLabel] ?: self.attributedText.string; }

- (void)_syncTextViewInsets {
  if (_textView == nil) return;
  const CGRect b = self.bounds, box = _nvHasContentBox ? _nvContentBox : b;
  const UIEdgeInsets inset = UIEdgeInsetsMake(
      CGRectGetMinY(box), CGRectGetMinX(box),
      std::max<CGFloat>(0.0, b.size.height - CGRectGetMaxY(box)),
      std::max<CGFloat>(0.0, b.size.width - CGRectGetMaxX(box)));
  if (!UIEdgeInsetsEqualToEdgeInsets(_textView.textContainerInset, inset)) {
    _textView.textContainerInset = inset;
  }
}

- (UITextView *)nvEnsureTextView {
  if (_textView != nil) return _textView;
  _storage = [[NSTextStorage alloc] init];
  _baselines = [[NvCssLineBaselines alloc] init];
  NvAppleTextLayoutManager *manager = [[NvAppleTextLayoutManager alloc] init];
  manager.delegate = _baselines;
  NSTextContainer *container = [[NSTextContainer alloc] initWithSize:CGSizeMake(self.bounds.size.width, CGFLOAT_MAX)];
  container.widthTracksTextView = YES;
  [manager addTextContainer:container];
  [_storage addLayoutManager:manager];
  UITextView *tv = [[UITextView alloc] initWithFrame:self.bounds textContainer:container];
  tv.clipsToBounds = NO;
#if !TARGET_OS_TV
  tv.editable = NO;
  tv.dataDetectorTypes = UIDataDetectorTypeNone;
#endif
  tv.selectable = YES;
  tv.scrollEnabled = NO;
  tv.delegate = self;
  tv.backgroundColor = UIColor.clearColor;
  tv.textContainer.lineFragmentPadding = 0.0;
  tv.contentInset = UIEdgeInsetsZero;
  tv.showsVerticalScrollIndicator = NO;
  tv.showsHorizontalScrollIndicator = NO;
  tv.textContainer.lineBreakMode = _nvLineBreakMode;
  tv.textContainer.maximumNumberOfLines = _nvMaxLines;
  tv.attributedText = self._fastLayer.nvAttributedText;
  _savedIsA11yElement = self.isAccessibilityElement;
  // Transfer wrapper accessibility metadata onto the materialized UITextView under one stable owner.
  tv.accessibilityElementsHidden = self.accessibilityElementsHidden;
  tv.isAccessibilityElement = self.isAccessibilityElement && !self.accessibilityElementsHidden;
  tv.accessibilityLabel = [super accessibilityLabel];
  tv.accessibilityHint = self.accessibilityHint;
  tv.accessibilityValue = self.accessibilityValue;
  tv.accessibilityTraits = self.accessibilityTraits;
  tv.accessibilityIdentifier = self.accessibilityIdentifier;
  _textView = tv;
  self.isAccessibilityElement = NO;
  self._fastLayer.nvSuppressPassiveDraw = YES;
  [self addSubview:tv];
  [self _syncTextViewInsets];
  return tv;
}

- (void)_collectActiveGestureStateTouches:(size_t *)outTouches active:(bool *)outActive {
  size_t touches = 0u;
  bool active = false;
  if (_textView != nil) {
    for (UIGestureRecognizer *gr in _textView.gestureRecognizers) {
      touches += static_cast<size_t>(gr.numberOfTouches);
      if (gr.state == UIGestureRecognizerStateBegan || gr.state == UIGestureRecognizerStateChanged) {
        active = true;
      }
    }
  }
  for (UIGestureRecognizer *gr in self.gestureRecognizers) {
    touches += static_cast<size_t>(gr.numberOfTouches);
    if (gr.state == UIGestureRecognizerStateBegan || gr.state == UIGestureRecognizerStateChanged) {
      active = true;
    }
  }
  if (outTouches != nullptr) *outTouches = touches;
  if (outActive != nullptr) *outActive = active;
}

- (void)_teardownTextViewForce:(BOOL)force {
  if (_textView == nil) return;
  if (!force) {
    size_t touches = 0u;
    bool active = false;
    [self _collectActiveGestureStateTouches:&touches active:&active];
    if (!nv_apple_selectable_text_should_teardown(
            _textView.isFirstResponder, static_cast<size_t>(_textView.selectedRange.length),
            touches, active, 0u, 0u)) {
      return;
    }
  }
  _teardownGeneration += 1u;
  _textView.delegate = nil;
  [_textView removeFromSuperview];
  _textView = nil; _storage = nil; _baselines = nil;
  [super setIsAccessibilityElement:_savedIsA11yElement];
  self._fastLayer.nvSuppressPassiveDraw = NO;
  [self._fastLayer setNeedsDisplay];
}

- (void)_scheduleDeferredPassiveTeardown {
  if (_textView == nil) return;
  // Wait past UIKit's long-press (500ms) and double-tap recognition window; each new touch or
  // selection event bumps `_teardownGeneration`, cancelling superseded timers cleanly.
  constexpr int64_t kPassiveTeardownDelayNs = 650LL * NSEC_PER_MSEC;
  const uint64_t gen = ++_teardownGeneration;
  __weak NvIosSelectableTextView *weakSelf = self;
  dispatch_after(dispatch_time(DISPATCH_TIME_NOW, kPassiveTeardownDelayNs), dispatch_get_main_queue(), ^{
    NvIosSelectableTextView *strongSelf = weakSelf;
    if (strongSelf == nil || strongSelf->_textView == nil) return;
    if (gen != strongSelf->_teardownGeneration) return;
    size_t touches = 0u;
    bool active = false;
    [strongSelf _collectActiveGestureStateTouches:&touches active:&active];
    if (nv_apple_selectable_text_should_teardown(
            strongSelf->_textView.isFirstResponder,
            static_cast<size_t>(strongSelf->_textView.selectedRange.length),
            touches, active, gen, strongSelf->_teardownGeneration)) {
      [strongSelf _teardownTextViewForce:NO];
    } else if (!strongSelf->_textView.isFirstResponder &&
               strongSelf->_textView.selectedRange.length == 0u &&
               (touches > 0u || active)) {
      // Finger is still held down (e.g. long scroll/press); re-arm past release so passive UITextView won't leak.
      [strongSelf _scheduleDeferredPassiveTeardown];
    }
  });
}

- (void)nvTeardownTextViewIfPassive {
  [self _teardownTextViewForce:NO];
}

- (void)textViewDidChangeSelection:(UITextView *)textView {
  if (textView == _textView && textView.selectedRange.length == 0u && !textView.isFirstResponder) {
    [self _scheduleDeferredPassiveTeardown];
  }
}

- (void)textViewDidEndEditing:(UITextView *)textView {
  if (textView == _textView) [self _scheduleDeferredPassiveTeardown];
}

- (void)setIsAccessibilityElement:(BOOL)isAccessibilityElement {
  _savedIsA11yElement = isAccessibilityElement;
  if (_textView != nil) {
    [super setIsAccessibilityElement:NO];
    _textView.isAccessibilityElement = isAccessibilityElement && !self.accessibilityElementsHidden;
  } else {
    [super setIsAccessibilityElement:isAccessibilityElement];
  }
}

- (void)setAccessibilityElementsHidden:(BOOL)accessibilityElementsHidden {
  [super setAccessibilityElementsHidden:accessibilityElementsHidden];
  if (_textView != nil) {
    _textView.accessibilityElementsHidden = accessibilityElementsHidden;
    _textView.isAccessibilityElement = _savedIsA11yElement && !accessibilityElementsHidden;
  }
}

- (void)setAccessibilityLabel:(nullable NSString *)accessibilityLabel {
  [super setAccessibilityLabel:accessibilityLabel];
  if (_textView != nil) _textView.accessibilityLabel = accessibilityLabel;
}

- (void)setAccessibilityValue:(nullable NSString *)accessibilityValue {
  [super setAccessibilityValue:accessibilityValue];
  if (_textView != nil) _textView.accessibilityValue = accessibilityValue;
}

- (void)setAccessibilityHint:(nullable NSString *)accessibilityHint {
  [super setAccessibilityHint:accessibilityHint];
  if (_textView != nil) _textView.accessibilityHint = accessibilityHint;
}

- (void)setAccessibilityTraits:(UIAccessibilityTraits)accessibilityTraits {
  [super setAccessibilityTraits:accessibilityTraits];
  if (_textView != nil) _textView.accessibilityTraits = accessibilityTraits;
}

- (void)setAccessibilityIdentifier:(nullable NSString *)accessibilityIdentifier {
  [super setAccessibilityIdentifier:accessibilityIdentifier];
  if (_textView != nil) _textView.accessibilityIdentifier = accessibilityIdentifier;
}

- (void)setHidden:(BOOL)hidden {
  [super setHidden:hidden];
  if (hidden) [self _teardownTextViewForce:YES];
}

- (void)setUserInteractionEnabled:(BOOL)userInteractionEnabled {
  [super setUserInteractionEnabled:userInteractionEnabled];
  if (!userInteractionEnabled) [self _teardownTextViewForce:YES];
}

- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window == nil) {
    [self _teardownTextViewForce:YES];
  } else {
    nv_sync_layer_contents_scale(self, _textView == nil);
  }
}

- (void)layoutSubviews {
  [super layoutSubviews];
  nv_sync_layer_contents_scale(self, _textView == nil);
  if (_textView != nil) {
    if (!CGRectEqualToRect(_textView.frame, self.bounds)) _textView.frame = self.bounds;
    [self _syncTextViewInsets];
  }
}

- (void)setAttributedText:(nullable NSAttributedString *)t {
  NSAttributedString *prev = self._fastLayer.nvAttributedText;
  if (prev == t || (prev != nil && t != nil && [prev isEqualToAttributedString:t])) return;
  self._fastLayer.nvAttributedText = t;
  if (_textView != nil) _textView.attributedText = t;
}

- (void)setNvLineBreakMode:(NSLineBreakMode)m {
  _nvLineBreakMode = m;
  if (_textView != nil) _textView.textContainer.lineBreakMode = m;
}

- (void)setNvMaxLines:(NSUInteger)m {
  _nvMaxLines = m;
  self._fastLayer.nvMaxLines = static_cast<uint32_t>(m);
  if (_textView != nil) _textView.textContainer.maximumNumberOfLines = m;
}

- (void)setNvNoWrap:(BOOL)n {
  _nvNoWrap = n;
  self._fastLayer.nvNoWrap = n;
}

- (void)setNvContentBox:(CGRect)b {
  _nvContentBox = b;
  _nvHasContentBox = YES;
  self._fastLayer.nvContentBox = b;
  [self _syncTextViewInsets];
}

- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
  if (!self.userInteractionEnabled || self.hidden || self.alpha < 0.01 || ![self pointInside:point withEvent:event]) {
    return nil;
  }
  UITextView *tv = [self nvEnsureTextView];
  [self _scheduleDeferredPassiveTeardown];
  return [tv hitTest:[self convertPoint:point toView:tv] withEvent:event] ?: tv;
}

- (void)nvResetForRecycle {
  _teardownGeneration += 1u;
  if (_textView != nil) { _textView.delegate = nil; [_textView removeFromSuperview]; _textView = nil; _storage = nil; _baselines = nil; }
  _nvHasContentBox = NO;
  _nvContentBox = CGRectZero;
  _nvLineBreakMode = NSLineBreakByWordWrapping;
  _nvMaxLines = 0u;
  _nvNoWrap = NO;
  _savedIsA11yElement = YES;
  self.isAccessibilityElement = YES;
  self.accessibilityElementsHidden = NO;
  self.accessibilityLabel = nil;
  self.accessibilityHint = nil;
  self.accessibilityValue = nil;
  self.accessibilityTraits = UIAccessibilityTraitStaticText;
  self.accessibilityIdentifier = nil;
  [self._fastLayer nvReset];
}
@end
#endif
