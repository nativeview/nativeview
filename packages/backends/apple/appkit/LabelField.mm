#import <TargetConditionals.h>
#if TARGET_OS_OSX
#import <nv/apple/component_view_base.h>
#import <nv/apple/mac_label_field.h>
#import <nv/apple/node_press.h>
#import <nv/apple/support.h>
#import <nv/apple/text_fast_path.h>
#import <nv/apple/text_layout.h>
#import "SelectionEditorInternal.h"

#import <objc/runtime.h>

#include <algorithm>
#include <cmath>

static char kNvWindowSelectionEditorKey;

@class NvAppleStaticTextView;

/// Single lazily-allocated `NSTextView` shared per `NSWindow` for selectable `NvAppleStaticTextView`
/// nodes. Configured with TextKit 1 (`NvCssLineBaselines` + zero `lineFragmentPadding` + `max_lines`
/// truncation) so mounting on top of `NvAppleTextLayout` causes zero baseline jump while delivering
/// 100% native macOS selection, double/triple-click, `Cmd+C`/`Cmd+A`, Services, Look Up, and BiDi.
@interface NvMacSelectionLayoutManager : NSLayoutManager
@end

@implementation NvMacSelectionLayoutManager
- (void)drawGlyphsForGlyphRange:(NSRange)glyphsToShow atPoint:(NSPoint)origin {
  [super drawGlyphsForGlyphRange:glyphsToShow atPoint:origin];
  nv::apple::draw_custom_deco_for_layout_manager(self, glyphsToShow, origin);
}
@end

@interface NvMacSelectionEditor : NSTextView <NvContinuousDragView>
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
    NSLayoutManager *layout = [[NvMacSelectionLayoutManager alloc] init];
    NvCssLineBaselines *baselines = [[NvCssLineBaselines alloc] init];
    layout.delegate = baselines;
    NSTextContainer *container = [[NSTextContainer alloc] initWithSize:NSMakeSize(100.0, CGFLOAT_MAX)];
    container.widthTracksTextView = YES;
    [layout addTextContainer:container];
    [storage addLayoutManager:layout];
    editor = [[NvMacSelectionEditor alloc] initWithFrame:NSZeroRect textContainer:container];
    editor->_nvStorage = storage; editor->_nvLayoutManager = layout;
    editor->_nvContainer = container; editor->_nvBaselines = baselines;
    editor.editable = NO; editor.selectable = YES; editor.drawsBackground = NO;
    editor.richText = YES; editor.importsGraphics = NO; editor.usesFindBar = NO;
    editor.automaticLinkDetectionEnabled = NO; editor.horizontallyResizable = NO;
    editor.verticallyResizable = NO; editor.textContainerInset = NSZeroSize;
    editor.fieldEditor = NO; editor.allowsUndo = NO; editor.usesFontPanel = NO;
    editor.usesRuler = NO; editor.accessibilityElement = NO;
    [[NSNotificationCenter defaultCenter] addObserver:editor
                                             selector:@selector(_nvWindowWillClose:)
                                                 name:NSWindowWillCloseNotification
                                               object:window];
    objc_setAssociatedObject(window, &kNvWindowSelectionEditorKey, editor, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  return editor;
}

- (void)dealloc { [[NSNotificationCenter defaultCenter] removeObserver:self]; _nvLayoutManager.delegate = nil; }
- (BOOL)nvOwnsContinuousDrag { return YES; }
- (void)_nvWindowWillClose:(NSNotification *)note { (void)note; if (NvAppleStaticTextView *host = self.nvHostView) [host nvEndTextSelection]; }
- (void)insertTab:(id)sender { (void)sender; if (NSWindow *win = self.window) [win selectNextKeyView:self]; }
- (void)insertBacktab:(id)sender { (void)sender; if (NSWindow *win = self.window) [win selectPreviousKeyView:self]; }

- (BOOL)resignFirstResponder {
  const BOOL ok = [super resignFirstResponder];
  if (ok && !self.nvDetaching) {
    NvAppleStaticTextView *host = self.nvHostView;
    if (host != nil) [host nvEndTextSelection];
  }
  return ok;
}

- (void)cancelOperation:(id)sender {
  const BOOL hadSelection = self.selectedRange.length > 0u;
  NSResponder *next = self.nvHostView.nextResponder;
  self.selectedRange = NSMakeRange(0, 0);
  if (self.window != nil && self.window.firstResponder == self) {
    [self.window makeFirstResponder:nil];
  } else {
    NvAppleStaticTextView *host = self.nvHostView;
    if (host != nil) [host nvEndTextSelection];
  }
  if (!hadSelection && next != nil) {
    [next tryToPerform:@selector(cancelOperation:) with:sender];
  }
}

- (void)setSelectedRanges:(NSArray<NSValue *> *)ranges
                 affinity:(NSSelectionAffinity)affinity
           stillSelecting:(BOOL)stillSelectingFlag {
  [super setSelectedRanges:ranges affinity:affinity stillSelecting:stillSelectingFlag];
  if (!self.nvDetaching) {
    if (NvAppleStaticTextView *host = self.nvHostView) {
      NSAccessibilityPostNotification(host, NSAccessibilitySelectedTextChangedNotification);
    }
  }
}

- (void)keyDown:(NSEvent *)event {
  if (!nv::apple::is_selection_nav_key_event(event)) {
    if (NSResponder *next = self.nvHostView.nextResponder) [next keyDown:event];
    return;
  }
  [super keyDown:event];
}

- (void)mouseDown:(NSEvent *)event {
  NvAppleStaticTextView *host = self.nvHostView;
  if (host != nil && host.nvSelectAll && event.clickCount >= 1) {
    [self selectAll:nil];
    if ((event.modifierFlags & NSEventModifierFlagControl) != 0u) {
      [super rightMouseDown:event];
    }
    return;
  }
  [super mouseDown:event];
}

- (void)rightMouseDown:(NSEvent *)event {
  NvAppleStaticTextView *host = self.nvHostView;
  if (host != nil && host.nvSelectAll) {
    [self selectAll:nil];
  }
  [super rightMouseDown:event];
}

@end

BOOL nv_apple_is_selection_editor(id _Nullable obj) { return [obj isKindOfClass:[NvMacSelectionEditor class]] ? YES : NO; }

BOOL nv_apple_maybe_dismiss_selection_editor_for_hit(NSWindow *_Nullable window, NSView *_Nullable hit) {
  if (window == nil || ![window.firstResponder isKindOfClass:[NvMacSelectionEditor class]]) return NO;
  if (nv_apple_is_selection_editor(hit) || [hit acceptsFirstResponder]) return NO;
  if ([hit isKindOfClass:[NvAppleStaticTextView class]] &&
      ((NvAppleStaticTextView *)hit).nvSelectable &&
      ((NvAppleStaticTextView *)hit).stringValue.length > 0u) {
    return NO;
  }
  for (NSView *v = hit; v != nil; v = v.superview) {
    if ([v isKindOfClass:[NvAppleContainerView class]] && ((NvAppleContainerView *)v).nvKeepFocusOnPress) {
      return YES;
    }
  }
  [window makeFirstResponder:nil];
  return NO;
}

using nv::apple::clamp_composed_range;
using nv::apple::sanitize_editor_box;
using nv::apple::text_is_left_anchored;

@implementation NvAppleStaticTextView {
  CGRect _nvContentBox;
  BOOL _nvHasContentBox;
  NSAttributedString *_attributedStringValue;
  NvAppleTextLayout *_layout;
  CGFloat _layoutDrawWidth;
  uint64_t _layoutGen;
  BOOL _layoutNoWrap;
  id _accessibilityValueOverride;
  __weak NvMacSelectionEditor *_activeEditor;
  BOOL _needsLayerRefresh;
}

- (instancetype)initWithFrame:(NSRect)frameRect {
  if ((self = [super initWithFrame:frameRect])) {
    self.wantsLayer = YES;
    self.layerContentsRedrawPolicy = NSViewLayerContentsRedrawOnSetNeedsDisplay;
  }
  return self;
}

- (CALayer *)makeBackingLayer { return [NvAppleFastTextLayer layer]; }
- (BOOL)wantsUpdateLayer { return YES; }
- (nullable NvAppleFastTextLayer *)nvFastTextLayer {
  return [self.layer isKindOfClass:[NvAppleFastTextLayer class]] ? (NvAppleFastTextLayer *)self.layer : nil;
}
- (void)viewDidChangeBackingProperties {
  [super viewDidChangeBackingProperties];
  _needsLayerRefresh = YES;
  [self setNeedsDisplay:YES];
}
- (void)viewDidChangeEffectiveAppearance {
  [super viewDidChangeEffectiveAppearance];
  _needsLayerRefresh = YES;
  [self setNeedsDisplay:YES];
}

- (BOOL)isFlipped { return YES; }
- (NSString *)stringValue { return _attributedStringValue != nil ? _attributedStringValue.string : @""; }
- (NSArray *)accessibilityChildren { return @[]; }
- (NSAccessibilityRole)accessibilityRole {
  NSAccessibilityRole r = [super accessibilityRole];
  return (r == nil || [r isEqualToString:NSAccessibilityGroupRole]) ? NSAccessibilityStaticTextRole : r;
}
- (id)accessibilityValue { return _accessibilityValueOverride ?: self.stringValue; }
- (void)setAccessibilityValue:(id)accessibilityValue { _accessibilityValueOverride = accessibilityValue; }
- (NSInteger)accessibilityNumberOfCharacters { return static_cast<NSInteger>(self.stringValue.length); }
- (NSRange)accessibilityVisibleCharacterRange { return NSMakeRange(0, self.stringValue.length); }
- (void)setHidden:(BOOL)hidden { if (hidden) [self nvEndTextSelection]; [super setHidden:hidden]; }
- (void)viewDidHide { [super viewDidHide]; [self nvEndTextSelection]; }
- (void)setFrameSize:(NSSize)newSize { [super setFrameSize:newSize]; if (_activeEditor != nil) [self _nvSyncActiveEditor]; }
- (void)setBounds:(NSRect)bounds { [super setBounds:bounds]; if (_activeEditor != nil) [self _nvSyncActiveEditor]; }
- (void)setBoundsOrigin:(NSPoint)newOrigin { [super setBoundsOrigin:newOrigin]; if (_activeEditor != nil) [self _nvSyncActiveEditor]; }
- (void)viewWillMoveToWindow:(nullable NSWindow *)newWindow {
  if (newWindow == nil || newWindow != self.window) [self nvEndTextSelection];
  [super viewWillMoveToWindow:newWindow];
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
  const BOOL emptinessChanged = ((_attributedStringValue.length == 0u) != (next.length == 0u));
  _attributedStringValue = next;
  if (_activeEditor != nil) [self _nvSyncActiveEditor];
  if (emptinessChanged && _nvSelectable && self.window != nil) [self.window invalidateCursorRectsForView:self];
  [self setNeedsDisplay:YES];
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
  if (editor != nil && editor.superview == self) {
    editor.nvDetaching = YES;
    editor.selectedRange = NSMakeRange(0, 0);
    [editor.nvStorage setAttributedString:[[NSAttributedString alloc] init]];
    editor.nvDetaching = NO;
  }
}

- (void)setNvSelectable:(BOOL)nvSelectable {
  if (_nvSelectable == nvSelectable) return;
  _nvSelectable = nvSelectable;
  if (!nvSelectable) [self nvEndTextSelection];
  if (self.window != nil) [self.window invalidateCursorRectsForView:self];
}

- (void)setNvNoWrap:(BOOL)nvNoWrap {
  if (_nvNoWrap == nvNoWrap) return;
  _nvNoWrap = nvNoWrap;
  _layout = nil;
  if (_activeEditor != nil) [self _nvSyncActiveEditor];
  [self setNeedsDisplay:YES];
}

- (void)setNvVisibilityHidden:(BOOL)nvVisibilityHidden {
  if (_nvVisibilityHidden == nvVisibilityHidden) return;
  _nvVisibilityHidden = nvVisibilityHidden;
  if (nvVisibilityHidden) [self nvEndTextSelection];
  if (self.window != nil) [self.window invalidateCursorRectsForView:self];
}

- (void)setNvPointerEventsNone:(BOOL)nvPointerEventsNone {
  if (_nvPointerEventsNone == nvPointerEventsNone) return;
  _nvPointerEventsNone = nvPointerEventsNone;
  if (nvPointerEventsNone) [self nvEndTextSelection];
  if (self.window != nil) [self.window invalidateCursorRectsForView:self];
}

- (void)addGestureRecognizer:(NSGestureRecognizer *)gestureRecognizer {
  [super addGestureRecognizer:gestureRecognizer];
  if (_nvSelectable && self.window != nil) [self.window invalidateCursorRectsForView:self];
}

- (void)removeGestureRecognizer:(NSGestureRecognizer *)gestureRecognizer {
  [super removeGestureRecognizer:gestureRecognizer];
  if (_nvSelectable && self.window != nil) [self.window invalidateCursorRectsForView:self];
}

- (void)resetCursorRects {
  [super resetCursorRects];
  if (_nvSelectable && !_nvVisibilityHidden && !_nvPointerEventsNone &&
      !nv::apple::takes_node_presses(self) && _attributedStringValue.length > 0u) {
    const NSRect box = sanitize_editor_box(nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox));
    if (box.size.width > 0.0 && box.size.height > 0.0) {
      [self addCursorRect:box cursor:NSCursor.IBeamCursor];
    }
  }
}

- (BOOL)nvOwnsNativePointer {
  return (_nvSelectable && !_nvVisibilityHidden && !_nvPointerEventsNone &&
          !nv::apple::takes_node_presses(self) && _attributedStringValue.length > 0u) ? YES : NO;
}

- (void)setNvContentBox:(CGRect)contentBox {
  if (_nvHasContentBox && CGRectEqualToRect(_nvContentBox, contentBox)) return;
  _nvContentBox = contentBox;
  _nvHasContentBox = YES;
  if (_activeEditor != nil) [self _nvSyncActiveEditor];
  if (_nvSelectable && self.window != nil) [self.window invalidateCursorRectsForView:self];
  [self setNeedsDisplay:YES];
}

- (void)_nvConfigureEditor:(NvMacSelectionEditor *)editor text:(NSAttributedString *)text {
  editor.userInterfaceLayoutDirection = self.userInterfaceLayoutDirection;
  const NSRect box = sanitize_editor_box(nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox));
  if (!NSEqualRects(editor.frame, box)) editor.frame = box;
  const BOOL unboundedWidth = _nvNoWrap && _nvMaxLines == 0u && text_is_left_anchored(text);
  editor.nvContainer.widthTracksTextView = !unboundedWidth;
  editor.nvContainer.containerSize = NSMakeSize(unboundedWidth ? CGFLOAT_MAX : box.size.width, CGFLOAT_MAX);
  nv::apple::configure_css_text_container(editor.nvContainer, _nvMaxLines);
}

- (void)_nvExpandOverflowEditorFrame:(NvMacSelectionEditor *)editor box:(NSRect)box unbounded:(BOOL)unbounded {
  [editor.nvLayoutManager ensureLayoutForTextContainer:editor.nvContainer];
  if (unbounded && !self.layer.masksToBounds) {
    const NSRect used = [editor.nvLayoutManager usedRectForTextContainer:editor.nvContainer];
    const NSRect expanded = NSMakeRect(box.origin.x, box.origin.y,
                                       std::max(box.size.width, std::ceil(used.size.width)),
                                       std::max(box.size.height, std::ceil(used.size.height)));
    if (!NSEqualRects(editor.frame, expanded)) editor.frame = expanded;
  }
}

- (void)_nvSyncActiveEditor {
  NvMacSelectionEditor *editor = _activeEditor;
  if (editor == nil || editor.nvHostView != self) return;
  NSAttributedString *text = self.attributedStringValue;
  if (text.length == 0u || _nvVisibilityHidden || _nvPointerEventsNone || self.isHiddenOrHasHiddenAncestor) {
    [self nvEndTextSelection];
    return;
  }
  const NSRect box = sanitize_editor_box(nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox));
  const BOOL unbounded = _nvNoWrap && _nvMaxLines == 0u && text_is_left_anchored(text);
  [self _nvConfigureEditor:editor text:text];
  if (![editor.nvStorage isEqualToAttributedString:text]) {
    NSArray<NSValue *> *prevRanges = [editor.selectedRanges copy];
    [editor.nvStorage setAttributedString:text];
    if (prevRanges.count > 1u) {
      NSMutableArray<NSValue *> *clamped = [NSMutableArray arrayWithCapacity:prevRanges.count];
      for (NSValue *v in prevRanges) {
        [clamped addObject:[NSValue valueWithRange:clamp_composed_range(text.string, v.rangeValue)]];
      }
      editor.selectedRanges = clamped;
    } else {
      const NSRange prevSel = prevRanges.count == 1u ? prevRanges[0].rangeValue : editor.selectedRange;
      editor.selectedRange = clamp_composed_range(text.string, prevSel);
    }
  }
  [self _nvExpandOverflowEditorFrame:editor box:box unbounded:unbounded];
}

- (nullable NSTextView *)nvBeginTextSelection {
  if (!_nvSelectable || _nvVisibilityHidden || _nvPointerEventsNone || self.window == nil ||
      self.isHiddenOrHasHiddenAncestor || self.attributedStringValue.length == 0u) {
    return nil;
  }
  if (NSTextView *existing = self.nvActiveSelectionEditor) {
    [self _nvSyncActiveEditor];
    if (self.window.firstResponder != existing && ![self.window makeFirstResponder:existing]) {
      [self nvEndTextSelection];
      return nil;
    }
    if (self.nvActiveSelectionEditor != existing || self.window == nil || self.window.firstResponder != existing) {
      [self nvEndTextSelection];
      return nil;
    }
    return existing;
  }
  NvMacSelectionEditor *editor = [NvMacSelectionEditor sharedEditorForWindow:self.window];
  NvAppleStaticTextView *prevHost = editor.nvHostView;
  if (prevHost != nil && prevHost != self) [prevHost nvEndTextSelection];
  editor.nvDetaching = NO;
  editor.nvHostView = self;
  _activeEditor = editor;
  NSAttributedString *text = self.attributedStringValue;
  const NSRect box = sanitize_editor_box(nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox));
  const BOOL unbounded = _nvNoWrap && _nvMaxLines == 0u && text_is_left_anchored(text);
  [self _nvConfigureEditor:editor text:text];
  [editor.nvStorage setAttributedString:text];
  editor.selectedRange = NSMakeRange(0, 0);
  [self _nvExpandOverflowEditorFrame:editor box:box unbounded:unbounded];
  if (editor.superview != self) [self addSubview:editor];
  if (![self.window makeFirstResponder:editor] ||
      self.nvActiveSelectionEditor != editor || self.window == nil || self.window.firstResponder != editor) {
    [self nvEndTextSelection];
    return nil;
  }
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

- (BOOL)acceptsFirstMouse:(NSEvent *)event {
  (void)event;
  return (!_nvVisibilityHidden && !_nvPointerEventsNone &&
          (_nvSelectable || nv::apple::takes_node_presses(self))) ? YES : NO;
}

- (NSView *)hitTest:(NSPoint)point {
  if (self.hidden || _nvVisibilityHidden || _nvPointerEventsNone || nv::apple::view_is_backface_culled(self)) {
    return nil;
  }
  const BOOL hittable = (_nvSelectable && _attributedStringValue.length > 0u) || nv::apple::takes_node_presses(self);
  if (!hittable) return nil;
  if (!self.layer.masksToBounds && self.superview != nil) {
    if (NSTextView *ed = self.nvActiveSelectionEditor) {
      const NSPoint local = [self convertPoint:point fromView:self.superview];
      if (NSPointInRect(local, ed.frame)) return ed;
    }
  }
  NSView *hit = [super hitTest:point];
  if (hit == nil || self.superview == nil) return hit;
  const NSPoint local = [self convertPoint:point fromView:self.superview];
  if (!nv::apple::clip_path_contains_point(self.layer, local, self.bounds.size) ||
      !nv::apple::box_shape_contains_point(self.layer, local, self.bounds.size)) {
    return nil;
  }
  return hit;
}

- (void)mouseDown:(NSEvent *)event {
  const BOOL pressable = nv::apple::takes_node_presses(self);
  const BOOL isCtrlClick = (event.modifierFlags & NSEventModifierFlagControl) != 0u;
  if (_nvSelectable && !_nvVisibilityHidden && !_nvPointerEventsNone &&
      (isCtrlClick || !pressable || event.clickCount >= 2) && self.window != nil &&
      self.attributedStringValue.length > 0u) {
    const BOOL wasIdle = (self.nvActiveSelectionEditor == nil);
    if (NSTextView *editor = [self nvBeginTextSelection]) {
      if (_nvSelectAll && event.clickCount >= 1) {
        [editor selectAll:nil];
        if (isCtrlClick) [editor rightMouseDown:event];
      } else if (wasIdle && (event.modifierFlags & NSEventModifierFlagShift) != 0u) {
        NSEvent *unshifted = [NSEvent mouseEventWithType:event.type
                                                location:event.locationInWindow
                                           modifierFlags:(event.modifierFlags & ~NSEventModifierFlagShift)
                                               timestamp:event.timestamp
                                            windowNumber:event.windowNumber
                                                 context:nil
                                             eventNumber:event.eventNumber
                                              clickCount:event.clickCount
                                                pressure:event.pressure];
        [editor mouseDown:unshifted ?: event];
      } else {
        [editor mouseDown:event];
      }
      return;
    }
  }
  [super mouseDown:event];
}

- (void)rightMouseDown:(NSEvent *)event {
  if (_nvSelectable && !_nvVisibilityHidden && !_nvPointerEventsNone && self.window != nil &&
      self.attributedStringValue.length > 0u) {
    if (NSTextView *editor = [self nvBeginTextSelection]) {
      if (_nvSelectAll) [editor selectAll:nil];
      [editor rightMouseDown:event];
      return;
    }
  }
  [super rightMouseDown:event];
}

- (nullable NSMenu *)menuForEvent:(NSEvent *)event {
  if (_nvSelectable && !_nvVisibilityHidden && !_nvPointerEventsNone && self.window != nil &&
      self.attributedStringValue.length > 0u) {
    if (NSTextView *editor = [self nvBeginTextSelection]) {
      if (_nvSelectAll) [editor selectAll:nil];
      return [editor menuForEvent:event];
    }
  }
  return [super menuForEvent:event];
}

- (void)quickLookWithEvent:(NSEvent *)event {
  if (_nvSelectable && !_nvVisibilityHidden && !_nvPointerEventsNone && self.window != nil &&
      self.attributedStringValue.length > 0u) {
    if (NSTextView *editor = [self nvBeginTextSelection]) {
      [editor quickLookWithEvent:event];
      return;
    }
  }
  [super quickLookWithEvent:event];
}

- (nullable NvAppleTextLayout *)_nvEnsureLayoutForBox:(CGRect)box {
  NSAttributedString *text = _attributedStringValue;
  const CGFloat width = box.size.width;
  if (text.length == 0u || width <= 0.0) return nil;
  const BOOL unboundedWidth = _nvNoWrap && _nvMaxLines == 0u && text_is_left_anchored(text);
  const CGFloat layoutW = unboundedWidth ? CGFLOAT_MAX : width;
  const uint64_t gen = [NvAppleTextLayout cacheGeneration];
  if (_layout == nil || _layoutGen != gen || _layoutDrawWidth != layoutW || _layoutNoWrap != unboundedWidth ||
      ![_layout matchesText:text maxLines:_nvMaxLines]) {
    _layout = [NvAppleTextLayout cachedLayoutForText:text width:layoutW maxLines:_nvMaxLines];
    _layoutDrawWidth = layoutW;
    _layoutGen = gen;
    _layoutNoWrap = unboundedWidth;
  }
  return _layout;
}

- (void)updateLayer {
  NvAppleFastTextLayer *fl = self.nvFastTextLayer;
  if (fl == nil) return;
  const CGFloat scale = self.window != nil && self.window.backingScaleFactor > 0.0
                            ? self.window.backingScaleFactor : 1.0;
  BOOL forceDisplay = _needsLayerRefresh;
  _needsLayerRefresh = NO;
  if (fl.contentsScale != scale) { fl.contentsScale = scale; forceDisplay = YES; }
  fl.nvMaxLines = _nvMaxLines;
  fl.nvNoWrap = _nvNoWrap;
  if (_nvHasContentBox) fl.nvContentBox = _nvContentBox;
  else fl.nvHasContentBox = NO;
  const BOOL editing = self.nvActiveSelectionEditor != nil;
  fl.nvSuppressPassiveDraw = editing;
  fl.nvAttributedText = _attributedStringValue;
  if (!editing) {
    if (forceDisplay) [fl setNeedsDisplay];
    NSAppearance *app = self.effectiveAppearance;
    if (app != nil) [app performAsCurrentDrawingAppearance:^{ [fl displayIfNeeded]; }];
    else [fl displayIfNeeded];
    if (!_nvSelectable || fl.nvUsedSingleLineFastPath) _layout = nil;
  }
}

- (BOOL)isAccessibilitySelectorAllowed:(SEL)selector {
  if (selector == @selector(setAccessibilitySelectedTextRange:)) return _nvSelectable;
  return [super isAccessibilitySelectorAllowed:selector];
}

- (NSString *)accessibilitySelectedText {
  NSTextView *ed = self.nvActiveSelectionEditor;
  if (ed == nil) return @"";
  const NSRange r = ed.selectedRange;
  NSString *s = self.stringValue;
  return (r.length > 0u && r.location <= s.length && r.length <= s.length - r.location) ? [s substringWithRange:r] : @"";
}

- (NSRange)accessibilitySelectedTextRange {
  NSTextView *ed = self.nvActiveSelectionEditor;
  return ed != nil ? ed.selectedRange : NSMakeRange(0, 0);
}

- (void)setAccessibilitySelectedTextRange:(NSRange)range {
  if (!_nvSelectable) return;
  if (range.location == 0u && range.length == 0u) {
    [self nvEndTextSelection];
    return;
  }
  NSTextView *ed = [self nvBeginTextSelection];
  if (ed == nil) return;
  ed.selectedRange = clamp_composed_range(self.stringValue, range);
}

- (nullable NSString *)accessibilityStringForRange:(NSRange)range {
  NSString *s = self.stringValue;
  if (range.location >= s.length || range.length == 0u) return @"";
  return [s substringWithRange:clamp_composed_range(s, range)];
}

- (NSRect)accessibilityFrameForRange:(NSRange)range {
  if (NSTextView *ed = self.nvActiveSelectionEditor) {
    const NSRect r = [ed accessibilityFrameForRange:range];
    if (!NSIsEmptyRect(r)) return r;
  }
  NSWindow *win = self.window;
  if (win == nil) return NSZeroRect;
  const CGRect box = nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox);
  NvAppleTextLayout *layout = [self _nvEnsureLayoutForBox:box];
  const CGRect local = layout != nil ? [layout boundingRectForCharacterRange:range] : CGRectZero;
  const NSRect target = !CGRectIsEmpty(local)
                            ? NSMakeRect(box.origin.x + local.origin.x, box.origin.y + local.origin.y,
                                         local.size.width, local.size.height)
                            : box;
  return [win convertRectToScreen:[self convertRect:target toView:nil]];
}

- (NSInteger)accessibilityLineForIndex:(NSInteger)index {
  if (NSTextView *ed = self.nvActiveSelectionEditor) return [ed accessibilityLineForIndex:index];
  if (index < 0) return 0;
  NvAppleTextLayout *layout = [self _nvEnsureLayoutForBox:nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox)];
  return layout != nil ? [layout lineIndexForCharacterIndex:static_cast<NSUInteger>(index)] : 0;
}

- (NSRange)accessibilityRangeForLine:(NSInteger)line {
  if (NSTextView *ed = self.nvActiveSelectionEditor) return [ed accessibilityRangeForLine:line];
  NvAppleTextLayout *layout = [self _nvEnsureLayoutForBox:nv_content_rect(self.bounds, _nvContentBox, _nvHasContentBox)];
  return layout != nil ? [layout characterRangeForLineIndex:line] : NSMakeRange(NSNotFound, 0);
}

- (void)nvResetForRecycle {
  [self nvEndTextSelection];
  _nvHasContentBox = NO; _attributedStringValue = nil; _layout = nil;
  _layoutDrawWidth = 0.0; _layoutGen = 0u; _nvMaxLines = 0u;
  _nvSelectable = NO; _nvSelectAll = NO; _nvNoWrap = NO;
  _nvVisibilityHidden = NO; _nvPointerEventsNone = NO;
  _accessibilityValueOverride = nil; self.accessibilityRole = nil;
  [self.nvFastTextLayer nvReset];
  [self setNeedsDisplay:YES];
}

@end
#endif
