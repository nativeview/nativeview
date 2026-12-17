#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/support.h>

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// Lightweight non-selectable `NodeKind::Text` view on macOS: a plain flipped `NSView` (no
/// `NSTextField`, no `NSControl`, no `NSTextFieldCell`, no field editor) that draws directly via
/// cached `NvAppleTextLayout`, exposes `NSAccessibilityStaticTextRole` + `accessibilityValue`,
/// passes hit-testing through unless pressable, and recycles cleanly through `PreallocPoolHost`.
@interface NvAppleStaticTextView : NSView <NvRecyclableTextView, NvContentBoxView>
@property (nonatomic, copy) NSAttributedString *attributedStringValue;
@property (nonatomic, readonly, copy) NSString *stringValue;
@property (nonatomic, assign) uint32_t nvMaxLines;
@property (nonatomic, assign) BOOL nvOverline;
@property (nonatomic, strong, nullable) NSColor *nvOverlineColor;
@end

/// Selectable `NodeKind::Text` label (`user-select: text | all`): a non-editable `NSTextField`
/// (selection via the field editor, static-text accessibility) whose `NvLabelCell` sizes its
/// attributed string with `nv::apple::attributed_text_size` (as the runtime's paragraph measurer
/// does) and draws it through `NvAppleTextLayout` (same line breaks, CSS baselines), so text fits
/// its measured box. Passes mouse hit-testing through to interactive ancestors unless selectable or
/// pressable, and paints `NV_TEXT_DECORATION_OVERLINE` when enabled.
@interface NvLabelTextField : NSTextField <NvRecyclableTextView, NvContentBoxView>
/// The node's `max_lines` (`0` = unlimited), as `native_paragraph_measure` sees it.
@property (nonatomic, assign) uint32_t nvMaxLines;
@property (nonatomic, assign) BOOL nvOverline;
@property (nonatomic, strong, nullable) NSColor *nvOverlineColor;
@end

/// `NSTextFieldCell` without its private text insets (2pt per side, 4pt when centered): sizes and
/// draws on the zero-inset layout the measurer uses (one cached `NvAppleTextLayout` per cell), and
/// selects through its own field editor on the same container and CSS baselines, so selected text
/// stays put and keeps its `max_lines` cap.
@interface NvLabelCell : NSTextFieldCell
/// The node's CSS content box relative to the field's bounds (text sits inside its padding).
@property (nonatomic, assign) CGRect nvContentBox;
@property (nonatomic, assign) BOOL nvHasContentBox;
- (void)nvResetLayoutCache;
- (void)nvResetForRecycle;
@end

NS_ASSUME_NONNULL_END
