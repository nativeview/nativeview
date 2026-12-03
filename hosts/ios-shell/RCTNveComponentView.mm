#import "RCTNveComponentView.h"
#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
#import "NveIosOsModules.h"
#endif
#import "NveAppleCanvasView.h"
#import "NveAppleSvgView.h"
#import "NveAppleComponentHost.h"
#import "NveAppleKeyboardObserver.h"
#import "NveAppleNodePress.h"
#import "NveAppleTextInputHints.h"
#import "NveAppleTextLayout.h"

#include <nve/generated/nve_tables.generated.h>

#include <unordered_map>
#include <unordered_set>

using nve::apple::NodeKind;
using nve::apple::NodeView;

/// Non-selectable label drawing its attributed text through `NveAppleTextLayout` (the zero-inset
/// TextKit layout `native_paragraph_measure` sized it with, CSS baselines included) at its top-left
/// instead of `UILabel`'s own vertically centered layout; also paints `NVE_TEXT_DECORATION_OVERLINE`
/// on its top edge.
@interface NveIosLabelView : UILabel
/// The node's `max_lines` (`0` = unlimited), as `native_paragraph_measure` sees it.
@property (nonatomic, assign) uint32_t nveMaxLines;
@property (nonatomic, assign) BOOL nveOverline;
@property (nonatomic, strong, nullable) UIColor *nveOverlineColor;
@end

@implementation NveIosLabelView {
  NveAppleTextLayout *_layout;  // the last drawn layout, reused while text, width, and line cap hold
}

- (void)drawTextInRect:(CGRect)rect {
  (void)rect;
  NSAttributedString *text = self.attributedText;
  const CGFloat width = self.bounds.size.width;
  if (text.length == 0u || width <= 0.0) return;
  if (_layout == nil || ![_layout isLayoutOfText:text width:width maxLines:self.nveMaxLines]) {
    _layout = [[NveAppleTextLayout alloc] initWithText:text width:width maxLines:self.nveMaxLines];
  }
  [_layout drawAtPoint:CGPointZero];
  if (self.nveOverline) {
    CGContextRef ctx = UIGraphicsGetCurrentContext();
    if (ctx != nullptr) {
      UIColor *col = self.nveOverlineColor ?: UIColor.labelColor;
      CGContextSaveGState(ctx);
      CGContextSetFillColorWithColor(ctx, col.CGColor);
      CGContextFillRect(ctx, CGRectMake(0.0, 0.0, width, 1.0));
      CGContextRestoreGState(ctx);
    }
  }
}
@end

/// Read-only, non-scrolling `UITextView` mounted strictly for `NodeKind::Text` nodes with
/// `user-select: text | all` so iOS provides native touch selection handles, loupe, and Copy/Look Up
/// without inflating every non-selectable label (`NveIosLabelView`).
@interface NveIosSelectableTextView : UITextView
@end

@implementation NveIosSelectableTextView
- (instancetype)initWithFrame:(CGRect)frame textContainer:(NSTextContainer *)textContainer {
  if ((self = [super initWithFrame:frame textContainer:textContainer])) {
    self.editable = NO;
    self.selectable = YES;
    self.scrollEnabled = NO;
    self.backgroundColor = UIColor.clearColor;
    self.textContainerInset = UIEdgeInsetsZero;
    self.textContainer.lineFragmentPadding = 0.0;
    self.contentInset = UIEdgeInsetsZero;
    self.showsVerticalScrollIndicator = NO;
    self.showsHorizontalScrollIndicator = NO;
    self.dataDetectorTypes = UIDataDetectorTypeNone;
  }
  return self;
}
@end

/// Single-line `NodeKind::TextInput`: text, placeholder and editing lay out in the node's CSS
/// content box (border + padding), vertically centered there as a web `<input>` centers them.
@interface NveIosTextField : UITextField <NveContentBoxView>
@end

@implementation NveIosTextField {
  CGRect _nveContentBox;  // relative to the bounds; empty: the whole bounds
}
- (void)setNveContentBox:(CGRect)contentBox {
  if (CGRectEqualToRect(_nveContentBox, contentBox)) return;
  _nveContentBox = contentBox;
  [self setNeedsLayout];
  [self setNeedsDisplay];
}
- (CGRect)nveTextRectForBounds:(CGRect)bounds {
  return CGRectIsEmpty(_nveContentBox) ? bounds : CGRectOffset(_nveContentBox, bounds.origin.x, bounds.origin.y);
}
- (CGRect)textRectForBounds:(CGRect)bounds {
  return [self nveTextRectForBounds:bounds];
}
- (CGRect)placeholderRectForBounds:(CGRect)bounds {
  return [self nveTextRectForBounds:bounds];
}
- (CGRect)editingRectForBounds:(CGRect)bounds {
  return [self nveTextRectForBounds:bounds];
}
@end

/// Multiline `NodeKind::TextInput`: text and placeholder start at the CSS content box's top-left.
@interface NveIosTextView : UITextView <NveContentBoxView>
@property (nonatomic, readonly) UILabel *nvePlaceholderLabel;
- (void)setNvePlaceholder:(nullable NSString *)placeholder font:(UIFont *)font color:(UIColor *)color;
- (void)updateNvePlaceholderVisibility;
@end

@implementation NveIosTextView {
  NSLayoutConstraint *_placeholderTop;
  NSLayoutConstraint *_placeholderLeading;
  NSLayoutConstraint *_placeholderTrailing;
}
- (instancetype)initWithFrame:(CGRect)frame textContainer:(NSTextContainer *)textContainer {
  if ((self = [super initWithFrame:frame textContainer:textContainer])) {
    self.textContainerInset = UIEdgeInsetsZero;
    self.textContainer.lineFragmentPadding = 0.0;  // CSS text starts at the content edge
    _nvePlaceholderLabel = [[UILabel alloc] initWithFrame:CGRectZero];
    _nvePlaceholderLabel.numberOfLines = 0;
    _nvePlaceholderLabel.userInteractionEnabled = NO;
    _nvePlaceholderLabel.translatesAutoresizingMaskIntoConstraints = NO;
    [self addSubview:_nvePlaceholderLabel];
    _placeholderTop = [_nvePlaceholderLabel.topAnchor constraintEqualToAnchor:self.topAnchor];
    _placeholderLeading = [_nvePlaceholderLabel.leadingAnchor constraintEqualToAnchor:self.leadingAnchor];
    _placeholderTrailing =
        [_nvePlaceholderLabel.trailingAnchor constraintLessThanOrEqualToAnchor:self.frameLayoutGuide.trailingAnchor];
    [NSLayoutConstraint activateConstraints:@[ _placeholderTop, _placeholderLeading, _placeholderTrailing ]];
  }
  return self;
}
- (void)setNveContentBox:(CGRect)contentBox {
  const CGSize size = self.bounds.size;
  const UIEdgeInsets insets = CGRectIsEmpty(contentBox)
                                  ? UIEdgeInsetsZero
                                  : UIEdgeInsetsMake(CGRectGetMinY(contentBox), CGRectGetMinX(contentBox),
                                                     size.height - CGRectGetMaxY(contentBox),
                                                     size.width - CGRectGetMaxX(contentBox));
  if (UIEdgeInsetsEqualToEdgeInsets(self.textContainerInset, insets)) return;
  self.textContainerInset = insets;
  _placeholderTop.constant = insets.top;
  _placeholderLeading.constant = insets.left;
  _placeholderTrailing.constant = -insets.right;
}
- (void)setNvePlaceholder:(nullable NSString *)placeholder font:(UIFont *)font color:(UIColor *)color {
  _nvePlaceholderLabel.text = placeholder;
  _nvePlaceholderLabel.font = font;
  _nvePlaceholderLabel.textColor = [color colorWithAlphaComponent:0.45];
  [self updateNvePlaceholderVisibility];
}
- (void)updateNvePlaceholderVisibility {
  _nvePlaceholderLabel.hidden = (self.text.length > 0u) || (_nvePlaceholderLabel.text.length == 0u);
}
@end

@interface RCTNveComponentView () <UITextFieldDelegate, UITextViewDelegate, UIScrollViewDelegate>
@end

@implementation RCTNveComponentView {
  BOOL _updatingScrollFrame;
  std::unordered_set<uint32_t> _readOnlyInputs;
  std::unordered_map<uint32_t, uint32_t> _maxLengthByNode;
  NveAppleKeyboardObserver *_windowInsetsObserver;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    if (self.nveHost != nil) {
      _windowInsetsObserver = [[NveAppleKeyboardObserver alloc] initWithView:self host:self.nveHost];
    }
#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[
        [UITraitUserInterfaceStyle class],
        [UITraitAccessibilityContrast class],
        [UITraitPreferredContentSizeCategory class],
        [UITraitDisplayScale class],
      ]
                         withAction:@selector(_nveTraitEnvironmentDidChange)];
    }
#endif
  }
  return self;
}

#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES
- (void)_nveTraitEnvironmentDidChange {
  nve::ios::notify_theme_changed();
}
#endif

- (void)dealloc {
  [_windowInsetsObserver invalidate];
}

- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window != nil) {
    [_windowInsetsObserver pushSafeAreaInsets:self.safeAreaInsets];
  }
}

- (void)safeAreaInsetsDidChange {
  [super safeAreaInsetsDidChange];
  [_windowInsetsObserver pushSafeAreaInsets:self.safeAreaInsets];
}

- (void)layoutSubviews {
  [super layoutSubviews];
  [_windowInsetsObserver pushSafeAreaInsets:self.safeAreaInsets];
  [_windowInsetsObserver syncInteractiveKeyboardLayoutGuide];
}

- (BOOL)nveWantsEventPayloadDictionary {
  if (self.onNveEvent != nil) return YES;
  id<RCTNveComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nveComponentView:didEmitEvent:payload:)]) return YES;
  return [self methodForSelector:@selector(handleNveEvent:payload:)] !=
         [RCTNveComponentView instanceMethodForSelector:@selector(handleNveEvent:payload:)];
}

- (void)handleNveEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  [super handleNveEvent:eventName payload:payload];
  id<RCTNveComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nveComponentView:didEmitEvent:payload:)]) {
    [delegate nveComponentView:self didEmitEvent:eventName payload:payload];
  }
}

- (CGSize)sizeThatFits:(CGSize)size {
  CGSize measured = CGSizeZero;
  if ([self measureNveSurfaceWithMaxWidth:size.width maxHeight:size.height outSize:&measured]) return measured;
  CGSize root = CGSizeZero;
  return [self.nveHost getRootLayoutSize:&root] ? root : [super sizeThatFits:size];
}

- (CGSize)intrinsicContentSize {
  CGSize measured = CGSizeZero;
  if ([self measureNveSurfaceWithMaxWidth:0.0 maxHeight:0.0 outSize:&measured]) return measured;
  CGSize root = CGSizeZero;
  return [self.nveHost getRootLayoutSize:&root] ? root : [super intrinsicContentSize];
}

#pragma mark - NveAppleComponentViewAdapter (UIKit)

- (UIView *)nveCreateNativeViewForNode:(const NodeView &)node {
  UIView *view = nil;
  switch (node.kind) {
    case NodeKind::Text: {
      const bool selectable = (node.style.user_select == NVE_USER_SELECT_TEXT ||
                               node.style.user_select == NVE_USER_SELECT_ALL);
      if (selectable) {
        view = [[NveIosSelectableTextView alloc] initWithFrame:CGRectZero textContainer:nil];
      } else {
        NveIosLabelView *label = [[NveIosLabelView alloc] initWithFrame:CGRectZero];
        label.numberOfLines = 0;
        view = label;
      }
      break;
    }
    case NodeKind::Image:
      view = [[NveAppleImageView alloc] initWithFrame:CGRectZero];
      break;
    case NodeKind::Scroll: {
      UIScrollView *scroll = [[UIScrollView alloc] initWithFrame:CGRectZero];
      scroll.delegate = self;
      view = scroll;
      break;
    }
    case NodeKind::TextInput: {
      if (node.semantics.multiline) {
        NveIosTextView *tv = [[NveIosTextView alloc] initWithFrame:CGRectZero textContainer:nil];
        tv.backgroundColor = UIColor.clearColor;
        tv.delegate = self;
        view = tv;
      } else {
        UITextField *field = [[NveIosTextField alloc] initWithFrame:CGRectZero];
        field.delegate = self;
        [field addTarget:self action:@selector(_handleTextFieldChanged:) forControlEvents:UIControlEventEditingChanged];
        view = field;
      }
      break;
    }
    case NodeKind::Canvas:
      view = [[NveAppleCanvasView alloc] initWithFrame:CGRectZero];
      break;
    case NodeKind::Svg:
      view = [[NveAppleSvgView alloc] initWithFrame:CGRectZero];
      break;
    case NodeKind::Container:
      view = [[NveAppleContainerView alloc] initWithFrame:CGRectZero];
      break;
  }
  view.tag = static_cast<NSInteger>(node.node_id);
  return view;
}

- (void)nveWillDestroyNativeView:(UIView *)view forNodeId:(uint32_t)nodeId {
  _readOnlyInputs.erase(nodeId);
  _maxLengthByNode.erase(nodeId);
  [self.nveHost clearTextInputStateForNodeId:nodeId];
  if ([view isKindOfClass:[UIScrollView class]] && ![view isKindOfClass:[NveIosSelectableTextView class]]) {
    ((UIScrollView *)view).delegate = nil;
  }
  if ([view isKindOfClass:[UITextField class]]) {
    UITextField *f = (UITextField *)view;
    [f removeTarget:self action:@selector(_handleTextFieldChanged:) forControlEvents:UIControlEventEditingChanged];
    f.delegate = nil;
  } else if ([view isKindOfClass:[UITextView class]] && ![view isKindOfClass:[NveIosSelectableTextView class]]) {
    ((UITextView *)view).delegate = nil;
  }
}

- (void)nveUpdateNativeView:(UIView *)view forNode:(const NodeView &)node image:(id)image {
  [super nveUpdateNativeView:view forNode:node image:image];
  view.tag = static_cast<NSInteger>(node.node_id);
  UIFont *font = nve::apple::platform_font(
      node.style.font_size, node.style.font_weight, node.style.italic, node.style.font_family);
  UIColor *color = nve::apple::color_from_rgba(node.style.text_rgba);
  if ([view isKindOfClass:[NveAppleImageView class]]) {
    nve::apple::update_image_view((NveAppleImageView *)view, image, node.image_fit, node.style.border_radius);
    view.tintColor = (node.image_tint_rgba >> 24u) != 0u ? nve::apple::color_from_rgba(node.image_tint_rgba) : nil;
  } else if ([view isKindOfClass:[UILabel class]]) {
    // The label draws its attributed string (font, color, alignment, wrap mode, line height all in
    // its attributes) through `NveAppleTextLayout`; `UILabel`'s font / color / alignment setters
    // would only rewrite that string on every update.
    UILabel *label = (UILabel *)view;
    const nve::apple::TextSpec spec = nve::apple::text_spec_from_style(node.style);
    if ([label isKindOfClass:[NveIosLabelView class]]) {
      NveIosLabelView *lbl = (NveIosLabelView *)label;
      if (lbl.nveMaxLines != node.style.max_lines) {
        lbl.nveMaxLines = node.style.max_lines;
        [lbl setNeedsDisplay];
      }
      const BOOL overline = (node.style.text_decoration & NVE_TEXT_DECORATION_OVERLINE) != 0u;
      if (lbl.nveOverline != overline || lbl.nveOverlineColor != color) {
        lbl.nveOverline = overline;
        lbl.nveOverlineColor = color;
        [lbl setNeedsDisplay];
      }
    }
    NSAttributedString *attributed =
        node.attributed_text != nil ? node.attributed_text : nve::apple::attributed_text(node.text, spec);
    if (![label.attributedText isEqualToAttributedString:attributed]) {
      label.attributedText = attributed;
    }
  } else if ([view isKindOfClass:[NveIosSelectableTextView class]]) {
    NveIosSelectableTextView *tv = (NveIosSelectableTextView *)view;
    const nve::apple::TextSpec spec = nve::apple::text_spec_from_style(node.style);
    const bool singleLineNoWrap = node.style.white_space == NVE_WHITE_SPACE_NO_WRAP;
    tv.textContainer.lineBreakMode = nve::apple::line_break_mode_for(spec, false);
    tv.textContainer.maximumNumberOfLines = singleLineNoWrap ? 1u : static_cast<NSUInteger>(node.style.max_lines);
    NSAttributedString *attributed =
        node.attributed_text != nil ? node.attributed_text : nve::apple::attributed_text(node.text, spec);
    if (![tv.attributedText isEqualToAttributedString:attributed]) {
      tv.attributedText = attributed;
    }
  } else if ([view isKindOfClass:[UITextField class]] || [view isKindOfClass:[UITextView class]]) {
    if (node.semantics.read_only || node.semantics.disabled) {
      _readOnlyInputs.insert(node.node_id);
    } else {
      _readOnlyInputs.erase(node.node_id);
    }
    if (node.semantics.max_length > 0u) {
      _maxLengthByNode[node.node_id] = node.semantics.max_length;
    } else {
      _maxLengthByNode.erase(node.node_id);
    }
    [self.nveHost setTextInputMaxLength:node.semantics.max_length forNodeId:node.node_id];
    NSString *nextVal = nve::apple::nsstring_from_utf8_or_empty(node.text);
    NSString *shown = [view isKindOfClass:[UITextField class]] ? (((UITextField *)view).text ?: @"")
                                                               : (((UITextView *)view).text ?: @"");
    const BOOL shouldWrite = [self.nveHost shouldApplyAppText:nextVal
                                                     toNodeId:node.node_id
                                                    shownText:shown
                                                hasMarkedText:nve::apple::is_text_input_composing_ime(view)];
    nve::apple::apply_text_input_props(view, node.text, node.semantics, shouldWrite == YES);
    if ([view isKindOfClass:[UITextField class]]) {
      UITextField *field = (UITextField *)view;
      field.textColor = color;
      field.font = font;
    } else {
      UITextView *tv = (UITextView *)view;
      tv.textColor = color;
      tv.font = font;
      if ([tv isKindOfClass:[NveIosTextView class]]) {
        [(NveIosTextView *)tv setNvePlaceholder:nve::apple::nsstring_or_nil_from_utf8(node.semantics.placeholder)
                                           font:font
                                          color:color];
      }
    }
  }

  if (node.kind == NodeKind::Scroll && [view isKindOfClass:[UIScrollView class]]) {
    UIScrollView *scroll = (UIScrollView *)view;
    const bool allow_x =
        node.scroll_axes == NVE_SCROLL_AXES_HORIZONTAL || node.scroll_axes == NVE_SCROLL_AXES_BOTH;
    const bool allow_y =
        node.scroll_axes == NVE_SCROLL_AXES_VERTICAL || node.scroll_axes == NVE_SCROLL_AXES_BOTH;
    const bool hide_bars = node.scrollbars == NVE_SCROLLBARS_NEVER;
    scroll.showsHorizontalScrollIndicator = allow_x && !hide_bars;
    scroll.showsVerticalScrollIndicator = allow_y && !hide_bars;
    const bool none_x = !allow_x || node.overscroll_behavior_x == NVE_OVERSCROLL_BEHAVIOR_NONE;
    const bool none_y = !allow_y || node.overscroll_behavior_y == NVE_OVERSCROLL_BEHAVIOR_NONE;
    scroll.bounces = !(none_x && none_y);
    scroll.alwaysBounceHorizontal =
        allow_x && node.scroll_bounce && node.overscroll_behavior_x != NVE_OVERSCROLL_BEHAVIOR_NONE;
    scroll.alwaysBounceVertical =
        allow_y && node.scroll_bounce && node.overscroll_behavior_y != NVE_OVERSCROLL_BEHAVIOR_NONE;
  }

  view.userInteractionEnabled = node.interactive || node.kind == NodeKind::Scroll || node.kind == NodeKind::TextInput ||
                                node.kind == NodeKind::Container || [view isKindOfClass:[NveIosSelectableTextView class]];
  NSArray<UIGestureRecognizer *> *taps = [view.gestureRecognizers
      filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(id gr, NSDictionary *) {
        return [gr isKindOfClass:[NveAppleNodePressRecognizer class]];
      }]];
  if (node.interactive && taps.count == 0) {
    [view addGestureRecognizer:[[NveAppleNodePressRecognizer alloc] initWithTarget:self action:@selector(_handleNodeTap:)]];
  } else if (!node.interactive) {
    for (UIGestureRecognizer *gr in taps) [view removeGestureRecognizer:gr];
  }
}

- (void)nveUpdateScrollView:(UIView *)scrollView contentSize:(CGSize)contentSize {
  if (![scrollView isKindOfClass:[UIScrollView class]]) return;
  UIScrollView *scroll = (UIScrollView *)scrollView;
  if (CGSizeEqualToSize(scroll.contentSize, contentSize)) return;
  _updatingScrollFrame = YES;
  scroll.contentSize = contentSize;
  _updatingScrollFrame = NO;
}

- (void)nveUpdateScrollView:(UIView *)scrollView
              contentOffset:(CGPoint)contentOffset
               explicitSeek:(BOOL)explicitSeek {
  if (![scrollView isKindOfClass:[UIScrollView class]]) return;
  UIScrollView *scroll = (UIScrollView *)scrollView;
  const CGFloat maxX = std::max<CGFloat>(0.0, scroll.contentSize.width - scroll.bounds.size.width);
  const CGFloat maxY = std::max<CGFloat>(0.0, scroll.contentSize.height - scroll.bounds.size.height);
  const CGPoint cur = scroll.contentOffset;
  if (!explicitSeek) {
    const BOOL outOfBounds = cur.x < -0.5 || cur.x > maxX + 0.5 || cur.y < -0.5 || cur.y > maxY + 0.5;
    if (scroll.isTracking || scroll.isDragging || scroll.isDecelerating || outOfBounds) return;
  }
  const CGPoint target = CGPointMake(std::clamp(contentOffset.x, static_cast<CGFloat>(0.0), maxX),
                                     std::clamp(contentOffset.y, static_cast<CGFloat>(0.0), maxY));
  if (std::abs(cur.x - target.x) <= 0.5 && std::abs(cur.y - target.y) <= 0.5) {
    return;
  }
  _updatingScrollFrame = YES;
  scroll.contentOffset = target;
  _updatingScrollFrame = NO;
}

#pragma mark - Input

- (void)scrollViewDidScroll:(UIScrollView *)scrollView {
  if (_updatingScrollFrame || [scrollView isKindOfClass:[UITextView class]]) return;
  const auto nodeId = static_cast<uint32_t>(scrollView.tag);
  if (nodeId == 0u) return;
  [self.nveHost dispatchScrollOnNodeId:nodeId
                                     x:static_cast<float>(scrollView.contentOffset.x)
                                     y:static_cast<float>(scrollView.contentOffset.y)
                          contentWidth:static_cast<float>(scrollView.contentSize.width)
                         contentHeight:static_cast<float>(scrollView.contentSize.height)];
}

- (BOOL)textFieldShouldBeginEditing:(UITextField *)textField {
  return _readOnlyInputs.count(static_cast<uint32_t>(textField.tag)) == 0u;
}

- (BOOL)textField:(UITextField *)textField shouldChangeCharactersInRange:(NSRange)range replacementString:(NSString *)string {
  const auto nodeId = static_cast<uint32_t>(textField.tag);
  if (_readOnlyInputs.count(nodeId) != 0u) return NO;
  const auto it = _maxLengthByNode.find(nodeId);
  const uint32_t maxLen = it != _maxLengthByNode.end() ? it->second : 0u;
  return nve::apple::should_allow_text_input_replacement(
      textField.text, range, string, maxLen, textField.markedTextRange != nil);
}

- (void)_handleTextFieldChanged:(UITextField *)field {
  const auto nodeId = static_cast<uint32_t>(field.tag);
  if (nodeId == 0u) return;
  UITextRange *marked = field.markedTextRange;
  NSString *markedText = marked != nil ? [field textInRange:marked] : nil;
  __weak UITextField *weakField = field;
  [self.nveHost handleTextInputEditOnNodeId:nodeId
                                       text:(field.text ?: @"")
                              hasMarkedText:(marked != nil)
                                 markedText:markedText
                                  writeBack:^(NSString *nextText) {
                                    if (weakField != nil) nve::apple::write_text_input_preserving_selection(weakField, nextText);
                                  }];
}

- (void)textFieldDidBeginEditing:(UITextField *)textField {
  if (const auto nodeId = static_cast<uint32_t>(textField.tag)) {
    [self.nveHost handleTextInputFocusOnNodeId:nodeId focused:YES];
  }
}

- (void)textFieldDidEndEditing:(UITextField *)textField {
  if (const auto nodeId = static_cast<uint32_t>(textField.tag)) {
    [self.nveHost handleTextInputFocusOnNodeId:nodeId focused:NO];
  }
}

- (BOOL)textFieldShouldReturn:(UITextField *)textField {
  const auto nodeId = static_cast<uint32_t>(textField.tag);
  if (nodeId == 0u || _readOnlyInputs.count(nodeId) != 0u) return NO;
  return [self.nveHost handleTextInputSubmitOnNodeId:nodeId
                                                text:(textField.text ?: @"")
                                       hasMarkedText:(textField.markedTextRange != nil)];
}

- (BOOL)textView:(UITextView *)textView shouldChangeTextInRange:(NSRange)range replacementText:(NSString *)text {
  const auto nodeId = static_cast<uint32_t>(textView.tag);
  if (_readOnlyInputs.count(nodeId) != 0u) return NO;
  const auto it = _maxLengthByNode.find(nodeId);
  const uint32_t maxLen = it != _maxLengthByNode.end() ? it->second : 0u;
  return nve::apple::should_allow_text_input_replacement(
      textView.text, range, text, maxLen, textView.markedTextRange != nil);
}

- (void)textViewDidBeginEditing:(UITextView *)textView {
  if (const auto nodeId = static_cast<uint32_t>(textView.tag)) {
    [self.nveHost handleTextInputFocusOnNodeId:nodeId focused:YES];
  }
}

- (void)textViewDidEndEditing:(UITextView *)textView {
  if (const auto nodeId = static_cast<uint32_t>(textView.tag)) {
    [self.nveHost handleTextInputFocusOnNodeId:nodeId focused:NO];
  }
}

- (void)textViewDidChangeSelection:(UITextView *)textView {
  if (textView.markedTextRange != nil) return;
  const auto nodeId = static_cast<uint32_t>(textView.tag);
  if (nodeId != 0u && [self.nveHost isTextInputComposingForNodeId:nodeId]) {
    [self textViewDidChange:textView];
  }
}

- (void)textViewDidChange:(UITextView *)textView {
  if ([textView isKindOfClass:[NveIosTextView class]]) {
    [(NveIosTextView *)textView updateNvePlaceholderVisibility];
  }
  const auto nodeId = static_cast<uint32_t>(textView.tag);
  if (nodeId == 0u) return;
  UITextRange *marked = textView.markedTextRange;
  NSString *markedText = marked != nil ? [textView textInRange:marked] : nil;
  __weak UITextView *weakTv = textView;
  [self.nveHost handleTextInputEditOnNodeId:nodeId
                                       text:(textView.text ?: @"")
                              hasMarkedText:(marked != nil)
                                 markedText:markedText
                                  writeBack:^(NSString *nextText) {
                                    UITextView *strongTv = weakTv;
                                    if (strongTv == nil) return;
                                    nve::apple::write_text_input_preserving_selection(strongTv, nextText);
                                    if ([strongTv isKindOfClass:[NveIosTextView class]]) {
                                      [(NveIosTextView *)strongTv updateNvePlaceholderVisibility];
                                    }
                                  }];
}

- (void)_handleNodeTap:(UITapGestureRecognizer *)recognizer {
  if (recognizer.view == nil) return;
  [self simulatePressOnNodeId:static_cast<uint32_t>(recognizer.view.tag) atPoint:[recognizer locationInView:recognizer.view]];
}

@end
