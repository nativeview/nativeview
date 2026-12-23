#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/support.h>

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// Unified `NodeKind::Text` view on macOS: a plain flipped `NSView` (no `NSTextField`, no
/// `NSControl`, no `NSTextFieldCell`) that draws directly via cached `NvAppleTextLayout`,
/// recycles through the single `PreallocPoolHost` text pool, and — when `nvSelectable` is `YES`
/// (`user-select: text | all`) — lazily attaches a single window-shared `NSTextView` selection
/// editor configured with the exact same `NvCssLineBaselines` and `max_lines` text container on
/// first `mouseDown:` / `rightMouseDown:` / `quickLookWithEvent:` / VoiceOver range selection.
@interface NvAppleStaticTextView : NSView <NvRecyclableTextView, NvContentBoxView>
@property (nonatomic, copy) NSAttributedString *attributedStringValue;
@property (nonatomic, readonly, copy) NSString *stringValue;
/// The node's `max_lines` (`0` = unlimited), as `native_paragraph_measure` sees it.
@property (nonatomic, assign) uint32_t nvMaxLines;
@property (nonatomic, assign) BOOL nvSelectable;
@property (nonatomic, assign) BOOL nvSelectAll;
@property (nonatomic, assign) BOOL nvNoWrap;
@property (nonatomic, assign) BOOL nvOverline;
@property (nonatomic, strong, nullable) NSColor *nvOverlineColor;
/// Non-nil only while this view actively owns the window's shared selection editor.
@property (nonatomic, readonly, nullable) NSTextView *nvActiveSelectionEditor;
/// Lazily attaches and focuses the window's shared selection editor on this view (returns `nil`
/// when not selectable, detached from a window, or empty).
- (nullable NSTextView *)nvBeginTextSelection;
/// Detaches and clears the shared selection editor if this view currently owns it.
- (void)nvEndTextSelection;
@end

NS_ASSUME_NONNULL_END
