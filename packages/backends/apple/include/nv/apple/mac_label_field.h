#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/support.h>
#import <nv/apple/table_plugin.h>
#import <nv/apple/text_fast_path.h>

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// Unified `NodeKind::Text` view on macOS: a plain flipped `NSView` (no `NSTextField`, no
/// `NSControl`, no `NSTextFieldCell`) that draws directly via cached `NvAppleTextLayout`,
/// recycles through the single `PreallocPoolHost` text pool, and — when `nvSelectable` is `YES`
/// (`user-select: text | all`) — lazily attaches a single window-shared `NSTextView` selection
/// editor configured with the exact same `NvCssLineBaselines` and `max_lines` text container on
/// first `mouseDown:` / `rightMouseDown:` / `quickLookWithEvent:` / VoiceOver range selection.
@interface NvAppleStaticTextView : NSView <NvRecyclableTextView, NvContentBoxView, NvNativePointerView>
@property (nonatomic, copy) NSAttributedString *attributedStringValue;
@property (nonatomic, readonly, copy) NSString *stringValue;
/// The node's `max_lines` (`0` = unlimited), as `native_paragraph_measure` sees it.
@property (nonatomic, assign) uint32_t nvMaxLines;
@property (nonatomic, assign) BOOL nvSelectable;
@property (nonatomic, assign) BOOL nvSelectAll;
@property (nonatomic, assign) BOOL nvNoWrap;
@property (nonatomic, assign) BOOL nvVisibilityHidden;
@property (nonatomic, assign) BOOL nvPointerEventsNone;
/// Non-nil only while this view actively owns the window's shared selection editor.
@property (nonatomic, readonly, nullable) NSTextView *nvActiveSelectionEditor;
/// Backing `NvAppleFastTextLayer` driving single-line CoreText + 16-bit monochrome rasters.
@property (nonatomic, readonly, nullable) NvAppleFastTextLayer *nvFastTextLayer;
/// Lazily attaches and focuses the window's shared selection editor on this view (returns `nil`
/// when not selectable, hidden, pointer-events-none, detached from a window, or empty).
- (nullable NSTextView *)nvBeginTextSelection;
/// Detaches and clears the shared selection editor if this view currently owns it.
- (void)nvEndTextSelection;
@end

/// Returns `YES` iff `obj` is the window-shared `NvMacSelectionEditor`.
BOOL nv_apple_is_selection_editor(id _Nullable obj);
/// Dismisses the window-shared `NvMacSelectionEditor` on click-outside `hit`, preserving active
/// selection when `hit` is the editor, selectable text, a focusable control, or inside a
/// `keep_focus_on_press` ancestor. Returns `YES` when a `keep_focus_on_press` chain preserved it.
BOOL nv_apple_maybe_dismiss_selection_editor_for_hit(NSWindow *_Nullable window, NSView *_Nullable hit);

NS_ASSUME_NONNULL_END
