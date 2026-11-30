#import "NveMacLabelField.h"
#import "NveAppleNodePress.h"
#import "NveAppleSupport.h"
#import "NveAppleTextLayout.h"

#include <cmath>

@implementation NveLabelCell {
  NveAppleTextLayout *_layout;  // the last drawn layout, reused while text, width, and line cap hold
  // This cell's field editor (built on first selection): the text storage owns the TextKit 1
  // stack the text view draws, which references it weakly; the layout manager's delegate is weak.
  NSTextStorage *_editorStorage;
  NSTextView *_editor;
  NveCssLineBaselines *_editorBaselines;
}

- (uint32_t)nveMaxLines {
  NSView *control = self.controlView;
  return [control isKindOfClass:[NveLabelTextField class]] ? ((NveLabelTextField *)control).nveMaxLines : 0u;
}

- (NveAppleTextLayout *)nveLayoutForWidth:(CGFloat)width {
  NSAttributedString *text = self.attributedStringValue;
  const uint32_t maxLines = self.nveMaxLines;
  if (_layout == nil || ![_layout isLayoutOfText:text width:width maxLines:maxLines]) {
    _layout = [[NveAppleTextLayout alloc] initWithText:text width:width maxLines:maxLines];
  }
  return _layout;
}

- (NSRect)titleRectForBounds:(NSRect)rect {
  return rect;
}

- (NSSize)cellSizeForBounds:(NSRect)rect {
  const CGSize size = nve::apple::attributed_text_size(self.attributedStringValue, rect.size.width, self.nveMaxLines);
  return NSMakeSize(std::ceil(size.width), std::ceil(size.height));
}

- (void)drawInteriorWithFrame:(NSRect)cellFrame inView:(NSView *)controlView {
  // While selected, the field editor draws the text over this cell.
  if ([controlView isKindOfClass:[NSControl class]] && ((NSControl *)controlView).currentEditor != nil) return;
  if (self.attributedStringValue.length == 0u || cellFrame.size.width <= 0.0) return;
  [[self nveLayoutForWidth:cellFrame.size.width] drawAtPoint:cellFrame.origin];
}

/// The window's shared field editor lays text out as plain TextKit (line fragment padding, bottom-
/// anchored fixed line heights, every line), so selected text would jump and lose its line cap.
/// This cell's own editor lays it out on the container and baselines `drawInteriorWithFrame:` uses.
- (NSTextView *)fieldEditorForView:(NSView *)controlView {
  if (_editor == nil) {
    _editorStorage = [[NSTextStorage alloc] init];
    NSLayoutManager *layout = [[NSLayoutManager alloc] init];
    _editorBaselines = [[NveCssLineBaselines alloc] init];
    layout.delegate = _editorBaselines;
    NSTextContainer *container =
        [[NSTextContainer alloc] initWithSize:NSMakeSize(controlView.bounds.size.width, CGFLOAT_MAX)];
    container.widthTracksTextView = YES;
    [layout addTextContainer:container];
    [_editorStorage addLayoutManager:layout];
    _editor = [[NSTextView alloc] initWithFrame:controlView.bounds textContainer:container];
    _editor.fieldEditor = YES;
  }
  nve::apple::configure_css_text_container(_editor.textContainer, self.nveMaxLines);
  return _editor;
}

@end

@implementation NveLabelTextField

+ (Class)cellClass {
  return [NveLabelCell class];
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
  }
  return self;
}

- (void)setNveMaxLines:(uint32_t)maxLines {
  if (_nveMaxLines == maxLines) return;
  _nveMaxLines = maxLines;
  [self invalidateIntrinsicContentSize];
  [self setNeedsDisplay:YES];
}

- (NSView *)hitTest:(NSPoint)point {
  return (self.selectable || nve::apple::takes_node_presses(self)) ? [super hitTest:point] : nil;
}

- (void)drawRect:(NSRect)dirtyRect {
  [super drawRect:dirtyRect];
  if (self.nveOverline && self.stringValue.length > 0 && self.bounds.size.width > 0.0) {
    NSColor *col = self.nveOverlineColor ?: NSColor.labelColor;
    [col setFill];
    // Pixel-aligned 1 pt stroke on the top edge (view is flipped) across the zero-inset text box:
    // a half-point offset smears it over two device rows at 1x and leaves device row 0 empty at 2x.
    NSRectFill(NSMakeRect(0.0, 0.0, self.bounds.size.width, 1.0));
  }
}

@end
