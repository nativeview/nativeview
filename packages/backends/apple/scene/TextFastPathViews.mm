#import <nv/apple/text_fast_path.h>

#if !TARGET_OS_OSX && !TARGET_OS_WATCH

#include <algorithm>

namespace {

constexpr uint32_t kDefaultOpaqueBlackRgba = 0xFF000000u;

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
    _nvOverlineRgba = kDefaultOpaqueBlackRgba;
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
- (void)setNvOverline:(BOOL)o {
  if (_nvOverline != o) { _nvOverline = o; self._fastLayer.nvOverline = o; }
}
- (void)setNvOverlineRgba:(uint32_t)c {
  if (_nvOverlineRgba != c) { _nvOverlineRgba = c; self._fastLayer.nvOverlineRgba = c; }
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
  _nvOverline = NO;
  _nvOverlineRgba = kDefaultOpaqueBlackRgba;
  [self._fastLayer nvReset];
}
@end

@implementation NvIosSelectableTextView {
  UITextView *_textView;
  CGRect _nvContentBox;
  BOOL _nvHasContentBox;
}

+ (Class)layerClass { return [NvAppleFastTextLayer class]; }

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    self.opaque = NO;
    self.backgroundColor = UIColor.clearColor;
    self.isAccessibilityElement = YES;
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
  UITextView *tv = [[UITextView alloc] initWithFrame:self.bounds textContainer:nil];
#if !TARGET_OS_TV
  tv.editable = NO;
  tv.dataDetectorTypes = UIDataDetectorTypeNone;
#endif
  tv.selectable = YES;
  tv.scrollEnabled = NO;
  tv.backgroundColor = UIColor.clearColor;
  tv.textContainer.lineFragmentPadding = 0.0;
  tv.contentInset = UIEdgeInsetsZero;
  tv.showsVerticalScrollIndicator = NO;
  tv.showsHorizontalScrollIndicator = NO;
  tv.textContainer.lineBreakMode = _nvLineBreakMode;
  tv.textContainer.maximumNumberOfLines = _nvMaxLines;
  tv.attributedText = self._fastLayer.nvAttributedText;
  // Transfer wrapper accessibility metadata onto the materialized UITextView under one stable owner.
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

- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window != nil) nv_sync_layer_contents_scale(self, _textView == nil);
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
  return [tv hitTest:[self convertPoint:point toView:tv] withEvent:event] ?: tv;
}

- (void)nvResetForRecycle {
  if (_textView != nil) { [_textView removeFromSuperview]; _textView = nil; }
  _nvHasContentBox = NO;
  _nvContentBox = CGRectZero;
  _nvLineBreakMode = NSLineBreakByWordWrapping;
  _nvMaxLines = 0u;
  _nvNoWrap = NO;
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
