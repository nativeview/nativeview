#import <nv/apple/mac_label_field.h>
#import <nv/apple/node_press.h>
#import <nv/apple/support.h>
#import <nv/apple/text_layout.h>

#include <cmath>

@implementation NvLabelCell {
  NvAppleTextLayout *_layout;  // the last drawn layout, reused while text, draw width, line cap, and cache epoch hold
  CGFloat _layoutDrawWidth;
  uint64_t _layoutGen;
  // This cell's field editor (built on first selection): the text storage owns the TextKit 1
  // stack the text view draws, which references it weakly; the layout manager's delegate is weak.
  NSTextStorage *_editorStorage;
  NSTextView *_editor;
  NvCssLineBaselines *_editorBaselines;
}

- (uint32_t)nvMaxLines {
  NSView *control = self.controlView;
  return [control isKindOfClass:[NvLabelTextField class]] ? ((NvLabelTextField *)control).nvMaxLines : 0u;
}

- (NvAppleTextLayout *)nvLayoutForWidth:(CGFloat)width {
  NSAttributedString *text = self.attributedStringValue;
  const uint32_t maxLines = self.nvMaxLines;
  const uint64_t gen = [NvAppleTextLayout cacheGeneration];
  if (_layout == nil || _layoutGen != gen || _layoutDrawWidth != width ||
      ![_layout matchesText:text maxLines:maxLines]) {
    _layout = [NvAppleTextLayout cachedLayoutForText:text width:width maxLines:maxLines];
    _layoutDrawWidth = width;
    _layoutGen = gen;
  }
  return _layout;
}

- (NSRect)titleRectForBounds:(NSRect)rect {
  return nv_content_rect(rect, self.nvContentBox, self.nvHasContentBox);
}

- (NSSize)cellSizeForBounds:(NSRect)rect {
  const CGSize size = nv::apple::attributed_text_size(self.attributedStringValue, rect.size.width, self.nvMaxLines);
  return NSMakeSize(std::ceil(size.width), std::ceil(size.height));
}

- (void)drawInteriorWithFrame:(NSRect)cellFrame inView:(NSView *)controlView {
  // While selected, the field editor draws the text over this cell.
  if ([controlView isKindOfClass:[NSControl class]] && ((NSControl *)controlView).currentEditor != nil) return;
  const NSRect box = [self titleRectForBounds:cellFrame];
  if (self.attributedStringValue.length == 0u || box.size.width <= 0.0) return;
  [[self nvLayoutForWidth:box.size.width] drawAtPoint:box.origin];
}

/// The window's shared field editor lays text out as plain TextKit (line fragment padding, bottom-
/// anchored fixed line heights, every line), so selected text would jump and lose its line cap.
/// This cell's own editor lays it out on the container and baselines `drawInteriorWithFrame:` uses.
- (NSTextView *)fieldEditorForView:(NSView *)controlView {
  if (_editor == nil) {
    _editorStorage = [[NSTextStorage alloc] init];
    NSLayoutManager *layout = [[NSLayoutManager alloc] init];
    _editorBaselines = [[NvCssLineBaselines alloc] init];
    layout.delegate = _editorBaselines;
    NSTextContainer *container =
        [[NSTextContainer alloc] initWithSize:NSMakeSize(controlView.bounds.size.width, CGFLOAT_MAX)];
    container.widthTracksTextView = YES;
    [layout addTextContainer:container];
    [_editorStorage addLayoutManager:layout];
    _editor = [[NSTextView alloc] initWithFrame:controlView.bounds textContainer:container];
    _editor.fieldEditor = YES;
  }
  nv::apple::configure_css_text_container(_editor.textContainer, self.nvMaxLines);
  return _editor;
}

- (void)nvResetLayoutCache {
  _layout = nil;
  _layoutDrawWidth = 0.0;
  _layoutGen = 0u;
}

- (void)nvResetForRecycle {
  self.nvHasContentBox = NO;
  [self nvResetLayoutCache];
  if (_editor != nil) {
    [_editor removeFromSuperview];
    _editor.selectedRange = NSMakeRange(0, 0);
    [_editorStorage setAttributedString:[[NSAttributedString alloc] init]];
    _editor = nil;
    _editorStorage = nil;
    _editorBaselines = nil;
  }
}

@end

@implementation NvLabelTextField {
  id _accessibilityValueOverride;
}

+ (Class)cellClass {
  return [NvLabelCell class];
}

- (instancetype)initWithFrame:(NSRect)frameRect {
  if ((self = [super initWithFrame:frameRect])) {
    self.editable = NO;
    self.selectable = NO;
    self.bordered = NO;
    self.drawsBackground = NO;
    self.usesSingleLineMode = NO;
    self.lineBreakMode = NSLineBreakByWordWrapping;
    self.cell.wraps = YES;
    self.cell.scrollable = NO;
    self.allowsEditingTextAttributes = YES;  // the field editor shows the attributed runs, not `font`
    self.wantsLayer = YES;
    self.layerContentsRedrawPolicy = NSViewLayerContentsRedrawOnSetNeedsDisplay;
  }
  return self;
}

- (void)setNvMaxLines:(uint32_t)maxLines {
  if (_nvMaxLines == maxLines) return;
  _nvMaxLines = maxLines;
  [self invalidateIntrinsicContentSize];
  [self setNeedsDisplay:YES];
}

- (void)setNvContentBox:(CGRect)contentBox {
  NvLabelCell *cell = (NvLabelCell *)self.cell;
  if (cell.nvHasContentBox && CGRectEqualToRect(cell.nvContentBox, contentBox)) return;
  cell.nvContentBox = contentBox;
  cell.nvHasContentBox = YES;
  [self setNeedsDisplay:YES];
}

- (NSView *)hitTest:(NSPoint)point {
  return (self.selectable || nv::apple::takes_node_presses(self)) ? [super hitTest:point] : nil;
}

- (void)drawRect:(NSRect)dirtyRect {
  (void)dirtyRect;
  if (self.currentEditor == nil && [self.cell isKindOfClass:[NvLabelCell class]]) {
    NvLabelCell *cell = (NvLabelCell *)self.cell;
    const NSRect box = [cell titleRectForBounds:self.bounds];
    if (cell.attributedStringValue.length > 0u && box.size.width > 0.0) {
      [[cell nvLayoutForWidth:box.size.width] drawAtPoint:box.origin];
    }
  } else {
    [super drawRect:dirtyRect];
  }
  if (self.nvOverline && self.stringValue.length > 0 && self.bounds.size.width > 0.0) {
    NSColor *col = self.nvOverlineColor ?: NSColor.labelColor;
    [col setFill];
    // Pixel-aligned 1 pt stroke on the top edge (view is flipped) across the zero-inset text box:
    // a half-point offset smears it over two device rows at 1x and leaves device row 0 empty at 2x.
    NSRectFill(NSMakeRect(0.0, 0.0, self.bounds.size.width, 1.0));
  }
}

- (id)accessibilityValue {
  return _accessibilityValueOverride ?: [super accessibilityValue];
}

- (void)setAccessibilityValue:(id)accessibilityValue {
  _accessibilityValueOverride = accessibilityValue;
}

- (void)nvResetForRecycle {
  _accessibilityValueOverride = nil;
  if (self.window != nil) {
    [self.window endEditingFor:self];
  }
  [self abortEditing];
  self.editable = NO;
  self.selectable = YES;
  self.attributedStringValue = [[NSAttributedString alloc] init];
  self.nvMaxLines = 0u;
  self.nvOverline = NO;
  self.nvOverlineColor = nil;
  self.usesSingleLineMode = NO;
  self.cell.wraps = YES;
  if ([self.cell isKindOfClass:[NvLabelCell class]]) {
    [(NvLabelCell *)self.cell nvResetForRecycle];
  }
  [self setNeedsDisplay:YES];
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

- (NSAttributedString *)attributedStringValue {
  if (_attributedStringValue == nil) _attributedStringValue = [[NSAttributedString alloc] init];
  return _attributedStringValue;
}

- (void)setAttributedStringValue:(NSAttributedString *)attributedStringValue {
  NSAttributedString *next = attributedStringValue != nil ? [attributedStringValue copy] : [[NSAttributedString alloc] init];
  if (_attributedStringValue != nil && [_attributedStringValue isEqualToAttributedString:next]) return;
  _attributedStringValue = next;
  [self setNeedsDisplay:YES];
}

- (NSString *)stringValue {
  return _attributedStringValue != nil ? _attributedStringValue.string : @"";
}

- (void)setNvMaxLines:(uint32_t)maxLines {
  if (_nvMaxLines == maxLines) return;
  _nvMaxLines = maxLines;
  [self setNeedsDisplay:YES];
}

- (NSView *)hitTest:(NSPoint)point {
  return nv::apple::takes_node_presses(self) ? [super hitTest:point] : nil;
}

- (void)setNvContentBox:(CGRect)contentBox {
  if (_nvHasContentBox && CGRectEqualToRect(_nvContentBox, contentBox)) return;
  _nvContentBox = contentBox;
  _nvHasContentBox = YES;
  [self setNeedsDisplay:YES];
}

- (void)drawRect:(NSRect)dirtyRect {
  (void)dirtyRect;
  NSAttributedString *text = _attributedStringValue;
  const CGRect box = nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox);
  const CGFloat width = box.size.width;
  if (text.length == 0u || width <= 0.0) return;
  const uint64_t gen = [NvAppleTextLayout cacheGeneration];
  if (_layout == nil || _layoutGen != gen || _layoutDrawWidth != width ||
      ![_layout matchesText:text maxLines:_nvMaxLines]) {
    _layout = [NvAppleTextLayout cachedLayoutForText:text width:width maxLines:_nvMaxLines];
    _layoutDrawWidth = width;
    _layoutGen = gen;
  }
  [_layout drawAtPoint:box.origin];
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

- (void)nvResetForRecycle {
  _nvHasContentBox = NO;
  _attributedStringValue = nil;
  _layout = nil;
  _layoutDrawWidth = 0.0;
  _layoutGen = 0u;
  _nvMaxLines = 0u;
  self.nvOverline = NO;
  self.nvOverlineColor = nil;
  _accessibilityValueOverride = nil;
  [self setNeedsDisplay:YES];
}

@end
