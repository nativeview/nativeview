#import <TargetConditionals.h>
#if TARGET_OS_OSX
#import <nv/apple/mac_label_field.h>
#import <nv/apple/node_press.h>
#import <nv/apple/support.h>
#import <nv/apple/text_layout.h>

#import <objc/runtime.h>

#include <algorithm>
#include <cmath>

static char kNvWindowSelectionEditorKey;

@class NvAppleStaticTextView;

/// Single lazily-allocated `NSTextView` shared per `NSWindow` for selectable `NvAppleStaticTextView`
/// nodes. Configured with TextKit 1 (`NvCssLineBaselines` + zero `lineFragmentPadding` + `max_lines`
/// truncation) so mounting on top of `NvAppleTextLayout` causes zero baseline jump while delivering
/// 100% native macOS selection, double/triple-click, `Cmd+C`/`Cmd+A`, Services, Look Up, and BiDi.
@interface NvMacSelectionEditor : NSTextView
@property (nonatomic, weak, nullable) NvAppleStaticTextView *nvHostView;
@property (nonatomic, assign) BOOL nvDetaching;
@property (nonatomic, strong, readonly) NSTextStorage *nvStorage;
@property (nonatomic, strong, readonly) NSLayoutManager *nvLayoutManager;
@property (nonatomic, strong, readonly) NSTextContainer *nvContainer;
@property (nonatomic, strong, readonly) NvCssLineBaselines *nvBaselines;
+ (NvMacSelectionEditor *)sharedEditorForWindow:(NSWindow *)window;
@end

@implementation NvMacSelectionEditor

+ (NvMacSelectionEditor *)sharedEditorForWindow:(NSWindow *)window {
  NvMacSelectionEditor *editor = objc_getAssociatedObject(window, &kNvWindowSelectionEditorKey);
  if (editor == nil) {
    NSTextStorage *storage = [[NSTextStorage alloc] init];
    NSLayoutManager *layout = [[NSLayoutManager alloc] init];
    NvCssLineBaselines *baselines = [[NvCssLineBaselines alloc] init];
    layout.delegate = baselines;
    NSTextContainer *container = [[NSTextContainer alloc] initWithSize:NSMakeSize(100.0, CGFLOAT_MAX)];
    container.widthTracksTextView = YES;
    [layout addTextContainer:container];
    [storage addLayoutManager:layout];
    editor = [[NvMacSelectionEditor alloc] initWithFrame:NSZeroRect textContainer:container];
    editor->_nvStorage = storage;
    editor->_nvLayoutManager = layout;
    editor->_nvContainer = container;
    editor->_nvBaselines = baselines;
    editor.editable = NO;
    editor.selectable = YES;
    editor.drawsBackground = NO;
    editor.richText = YES;
    editor.importsGraphics = NO;
    editor.usesFindBar = NO;
    editor.automaticLinkDetectionEnabled = NO;
    editor.horizontallyResizable = NO;
    editor.verticallyResizable = NO;
    editor.textContainerInset = NSZeroSize;
    editor.fieldEditor = YES;
    objc_setAssociatedObject(window, &kNvWindowSelectionEditorKey, editor, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  return editor;
}

- (void)dealloc {
  _nvLayoutManager.delegate = nil;
}

- (BOOL)resignFirstResponder {
  const BOOL ok = [super resignFirstResponder];
  if (ok && !self.nvDetaching) {
    NvAppleStaticTextView *host = self.nvHostView;
    if (host != nil) [host nvEndTextSelection];
  }
  return ok;
}

- (void)cancelOperation:(id)sender {
  (void)sender;
  self.selectedRange = NSMakeRange(0, 0);
  if (self.window != nil && self.window.firstResponder == self) {
    [self.window makeFirstResponder:nil];
  } else {
    NvAppleStaticTextView *host = self.nvHostView;
    if (host != nil) [host nvEndTextSelection];
  }
}

@end

@implementation NvAppleStaticTextView {
  CGRect _nvContentBox;
  BOOL _nvHasContentBox;
  NSAttributedString *_attributedStringValue;
  NvAppleTextLayout *_layout;
  CGFloat _layoutDrawWidth;
  uint64_t _layoutGen;
  id _accessibilityValueOverride;
  __weak NvMacSelectionEditor *_activeEditor;
}

- (instancetype)initWithFrame:(NSRect)frameRect {
  if ((self = [super initWithFrame:frameRect])) {
    self.wantsLayer = YES;
    self.layerContentsRedrawPolicy = NSViewLayerContentsRedrawOnSetNeedsDisplay;
  }
  return self;
}

- (BOOL)isFlipped {
  return YES;
}

- (nullable NSTextView *)nvActiveSelectionEditor {
  NvMacSelectionEditor *ed = _activeEditor;
  return (ed != nil && ed.nvHostView == self && ed.superview == self) ? ed : nil;
}

- (NSAttributedString *)attributedStringValue {
  if (_attributedStringValue == nil) _attributedStringValue = [[NSAttributedString alloc] init];
  return _attributedStringValue;
}

- (void)setAttributedStringValue:(NSAttributedString *)attributedStringValue {
  NSAttributedString *next = attributedStringValue != nil ? [attributedStringValue copy] : [[NSAttributedString alloc] init];
  if (_attributedStringValue != nil && [_attributedStringValue isEqualToAttributedString:next]) return;
  _attributedStringValue = next;
  if (_activeEditor != nil) [self _nvSyncActiveEditor];
  [self setNeedsDisplay:YES];
}

- (NSString *)stringValue {
  return _attributedStringValue != nil ? _attributedStringValue.string : @"";
}

- (void)setNvMaxLines:(uint32_t)maxLines {
  if (_nvMaxLines == maxLines) return;
  _nvMaxLines = maxLines;
  if (_activeEditor != nil) [self _nvSyncActiveEditor];
  [self setNeedsDisplay:YES];
}

- (void)dealloc {
  NvMacSelectionEditor *editor = _activeEditor;
  _activeEditor = nil;
  if (editor != nil && (editor.nvHostView == self || editor.superview == self)) {
    editor.nvDetaching = YES;
    editor.selectedRange = NSMakeRange(0, 0);
    [editor.nvStorage setAttributedString:[[NSAttributedString alloc] init]];
    if (editor.superview == self) [editor removeFromSuperview];
    if (editor.nvHostView == self) editor.nvHostView = nil;
    editor.nvDetaching = NO;
  }
}

- (void)setHidden:(BOOL)hidden {
  if (hidden) [self nvEndTextSelection];
  [super setHidden:hidden];
}

- (void)setNvSelectable:(BOOL)nvSelectable {
  if (_nvSelectable == nvSelectable) return;
  _nvSelectable = nvSelectable;
  if (!nvSelectable) [self nvEndTextSelection];
}

- (void)setNvNoWrap:(BOOL)nvNoWrap {
  if (_nvNoWrap == nvNoWrap) return;
  _nvNoWrap = nvNoWrap;
  if (_activeEditor != nil) [self _nvSyncActiveEditor];
}

- (void)setFrameSize:(NSSize)newSize {
  [super setFrameSize:newSize];
  if (_activeEditor != nil) [self _nvSyncActiveEditor];
}

- (void)viewWillMoveToWindow:(nullable NSWindow *)newWindow {
  if (newWindow == nil || newWindow != self.window) [self nvEndTextSelection];
  [super viewWillMoveToWindow:newWindow];
}

- (void)setNvContentBox:(CGRect)contentBox {
  if (_nvHasContentBox && CGRectEqualToRect(_nvContentBox, contentBox)) return;
  _nvContentBox = contentBox;
  _nvHasContentBox = YES;
  if (_activeEditor != nil) [self _nvSyncActiveEditor];
  [self setNeedsDisplay:YES];
}

- (void)_nvSyncActiveEditor {
  NvMacSelectionEditor *editor = _activeEditor;
  if (editor == nil || editor.nvHostView != self) return;
  NSAttributedString *text = self.attributedStringValue;
  if (text.length == 0u) {
    [self nvEndTextSelection];
    return;
  }
  const NSRect box = nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox);
  if (!NSEqualRects(editor.frame, box)) editor.frame = box;
  const BOOL unboundedWidth = _nvNoWrap && _nvMaxLines == 0u;
  editor.nvContainer.widthTracksTextView = !unboundedWidth;
  editor.nvContainer.containerSize =
      NSMakeSize(unboundedWidth ? CGFLOAT_MAX : std::max<CGFloat>(0.0, box.size.width), CGFLOAT_MAX);
  nv::apple::configure_css_text_container(editor.nvContainer, _nvMaxLines);
  if (![editor.nvStorage isEqualToAttributedString:text]) {
    const NSRange prevSel = editor.selectedRange;
    [editor.nvStorage setAttributedString:text];
    const NSUInteger len = text.length;
    const NSUInteger loc = std::min(prevSel.location, len);
    const NSUInteger selLen = std::min(prevSel.length, len - loc);
    editor.selectedRange = NSMakeRange(loc, selLen);
  }
  [editor.nvLayoutManager ensureLayoutForTextContainer:editor.nvContainer];
}

- (nullable NSTextView *)nvBeginTextSelection {
  if (!_nvSelectable || self.window == nil || self.isHiddenOrHasHiddenAncestor ||
      self.attributedStringValue.length == 0u) {
    return nil;
  }
  if (NSTextView *existing = self.nvActiveSelectionEditor) {
    [self _nvSyncActiveEditor];
    if (self.window.firstResponder != existing) [self.window makeFirstResponder:existing];
    return existing;
  }
  NvMacSelectionEditor *editor = [NvMacSelectionEditor sharedEditorForWindow:self.window];
  NvAppleStaticTextView *prevHost = editor.nvHostView;
  if (prevHost != nil && prevHost != self) [prevHost nvEndTextSelection];
  editor.nvDetaching = NO;
  editor.nvHostView = self;
  _activeEditor = editor;
  const NSRect box = nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox);
  editor.frame = box;
  const BOOL unboundedWidth = _nvNoWrap && _nvMaxLines == 0u;
  editor.nvContainer.widthTracksTextView = !unboundedWidth;
  editor.nvContainer.containerSize =
      NSMakeSize(unboundedWidth ? CGFLOAT_MAX : std::max<CGFloat>(0.0, box.size.width), CGFLOAT_MAX);
  nv::apple::configure_css_text_container(editor.nvContainer, _nvMaxLines);
  [editor.nvStorage setAttributedString:self.attributedStringValue];
  editor.selectedRange = NSMakeRange(0, 0);
  [editor.nvLayoutManager ensureLayoutForTextContainer:editor.nvContainer];
  if (editor.superview != self) [self addSubview:editor];
  [self.window makeFirstResponder:editor];
  [self setNeedsDisplay:YES];
  return editor;
}

- (void)nvEndTextSelection {
  NvMacSelectionEditor *editor = _activeEditor;
  _activeEditor = nil;
  if (editor == nil) return;
  if (editor.nvHostView != self && editor.superview != self) return;
  editor.nvDetaching = YES;
  if (editor.window != nil && editor.window.firstResponder == editor) {
    [editor.window makeFirstResponder:nil];
  }
  editor.selectedRange = NSMakeRange(0, 0);
  [editor.nvStorage setAttributedString:[[NSAttributedString alloc] init]];
  if (editor.superview == self) [editor removeFromSuperview];
  if (editor.nvHostView == self) editor.nvHostView = nil;
  editor.nvDetaching = NO;
  [self setNeedsDisplay:YES];
}

- (NSView *)hitTest:(NSPoint)point {
  return (_nvSelectable || nv::apple::takes_node_presses(self)) ? [super hitTest:point] : nil;
}

- (void)mouseDown:(NSEvent *)event {
  const BOOL pressable = nv::apple::takes_node_presses(self);
  if (_nvSelectable && (!pressable || event.clickCount >= 2) && self.window != nil &&
      self.attributedStringValue.length > 0u) {
    if (NSTextView *editor = [self nvBeginTextSelection]) {
      if (_nvSelectAll && event.clickCount == 1) {
        [editor selectAll:nil];
      } else {
        [editor mouseDown:event];
      }
      return;
    }
  }
  [super mouseDown:event];
}

- (void)rightMouseDown:(NSEvent *)event {
  if (_nvSelectable && self.window != nil && self.attributedStringValue.length > 0u) {
    if (NSTextView *editor = [self nvBeginTextSelection]) {
      [editor rightMouseDown:event];
      return;
    }
  }
  [super rightMouseDown:event];
}

- (void)quickLookWithEvent:(NSEvent *)event {
  if (_nvSelectable && self.window != nil && self.attributedStringValue.length > 0u) {
    if (NSTextView *editor = [self nvBeginTextSelection]) {
      [editor quickLookWithEvent:event];
      return;
    }
  }
  [super quickLookWithEvent:event];
}

- (void)drawRect:(NSRect)dirtyRect {
  (void)dirtyRect;
  NSAttributedString *text = _attributedStringValue;
  const CGRect box = nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox);
  const CGFloat width = box.size.width;
  if (text.length == 0u || width <= 0.0) return;
  if (self.nvActiveSelectionEditor == nil) {
    const uint64_t gen = [NvAppleTextLayout cacheGeneration];
    if (_layout == nil || _layoutGen != gen || _layoutDrawWidth != width ||
        ![_layout matchesText:text maxLines:_nvMaxLines]) {
      _layout = [NvAppleTextLayout cachedLayoutForText:text width:width maxLines:_nvMaxLines];
      _layoutDrawWidth = width;
      _layoutGen = gen;
    }
    [_layout drawAtPoint:box.origin];
  }
  if (self.nvOverline) {
    NSColor *col = self.nvOverlineColor ?: NSColor.labelColor;
    [col setFill];
    NSRectFill(NSMakeRect(box.origin.x, box.origin.y, width, 1.0));
  }
}

- (NSAccessibilityRole)accessibilityRole {
  return [super accessibilityRole] ?: NSAccessibilityStaticTextRole;
}

- (id)accessibilityValue {
  return _accessibilityValueOverride ?: self.stringValue;
}

- (void)setAccessibilityValue:(id)accessibilityValue {
  _accessibilityValueOverride = accessibilityValue;
}

- (NSInteger)accessibilityNumberOfCharacters {
  return static_cast<NSInteger>(self.stringValue.length);
}

- (NSString *)accessibilitySelectedText {
  NSTextView *ed = self.nvActiveSelectionEditor;
  if (ed == nil) return @"";
  const NSRange r = ed.selectedRange;
  NSString *s = self.stringValue;
  return (r.length > 0u && NSMaxRange(r) <= s.length) ? [s substringWithRange:r] : @"";
}

- (NSRange)accessibilitySelectedTextRange {
  NSTextView *ed = self.nvActiveSelectionEditor;
  return ed != nil ? ed.selectedRange : NSMakeRange(0, 0);
}

- (void)setAccessibilitySelectedTextRange:(NSRange)range {
  if (!_nvSelectable) return;
  NSTextView *ed = [self nvBeginTextSelection];
  if (ed == nil) return;
  const NSUInteger len = self.stringValue.length;
  const NSUInteger loc = std::min(range.location, len);
  const NSUInteger selLen = std::min(range.length, len - loc);
  ed.selectedRange = NSMakeRange(loc, selLen);
}

- (NSRange)accessibilityVisibleCharacterRange {
  return NSMakeRange(0, self.stringValue.length);
}

- (nullable NSString *)accessibilityStringForRange:(NSRange)range {
  NSString *s = self.stringValue;
  const NSUInteger len = s.length;
  if (range.location >= len || range.length == 0u) return @"";
  const NSUInteger clampedLen = std::min(range.length, len - range.location);
  return [s substringWithRange:NSMakeRange(range.location, clampedLen)];
}

- (NSRect)accessibilityFrameForRange:(NSRange)range {
  if (NSTextView *ed = self.nvActiveSelectionEditor) {
    const NSRect r = [ed accessibilityFrameForRange:range];
    if (!NSIsEmptyRect(r)) return r;
  }
  NSWindow *win = self.window;
  if (win == nil) return NSZeroRect;
  const NSRect inWin = [self convertRect:nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox) toView:nil];
  return [win convertRectToScreen:inWin];
}

- (NSInteger)accessibilityLineForIndex:(NSInteger)index {
  if (NSTextView *ed = self.nvActiveSelectionEditor) return [ed accessibilityLineForIndex:index];
  return 0;
}

- (NSRange)accessibilityRangeForLine:(NSInteger)line {
  if (NSTextView *ed = self.nvActiveSelectionEditor) return [ed accessibilityRangeForLine:line];
  return line == 0 ? NSMakeRange(0, self.stringValue.length) : NSMakeRange(NSNotFound, 0);
}

- (void)nvResetForRecycle {
  [self nvEndTextSelection];
  _nvHasContentBox = NO;
  _attributedStringValue = nil;
  _layout = nil;
  _layoutDrawWidth = 0.0;
  _layoutGen = 0u;
  _nvMaxLines = 0u;
  _nvSelectable = NO;
  _nvSelectAll = NO;
  _nvNoWrap = NO;
  self.nvOverline = NO;
  self.nvOverlineColor = nil;
  _accessibilityValueOverride = nil;
  [self setNeedsDisplay:YES];
}

@end
#endif
