#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/support.h>

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// `NodeKind::Text` label: a non-editable `NSTextField` (selection via the field editor,
/// static-text accessibility) whose `NvLabelCell` sizes its attributed string with
/// `nv::apple::attributed_text_size` (as the runtime's paragraph measurer does) and draws it
/// through `NvAppleTextLayout` (same line breaks, CSS baselines), so text fits its measured box.
/// Passes mouse hit-testing through to interactive ancestors unless selectable or pressable, and
/// paints `NV_TEXT_DECORATION_OVERLINE` when enabled.
@interface NvLabelTextField : NSTextField <NvRecyclableTextView>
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
- (void)nvResetLayoutCache;
@end

NS_ASSUME_NONNULL_END
