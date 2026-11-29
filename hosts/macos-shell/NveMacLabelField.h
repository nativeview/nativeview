#pragma once

#import <AppKit/AppKit.h>

#include <cstdint>

NS_ASSUME_NONNULL_BEGIN

/// `NodeKind::Text` label: a non-editable `NSTextField` (selection via the field editor,
/// static-text accessibility) whose `NveLabelCell` sizes and draws its attributed string through
/// `nve::apple::attributed_text_size` / `draw_attributed_text` — the zero-inset TextKit layout the
/// runtime's paragraph measurer uses — so text always fits the box layout measured for it.
/// Passes mouse hit-testing through to interactive ancestors unless selectable or pressable, and
/// paints `NVE_TEXT_DECORATION_OVERLINE` when enabled.
@interface NveLabelTextField : NSTextField
/// The node's `max_lines` (`0` = unlimited), as `native_paragraph_measure` sees it.
@property (nonatomic, assign) uint32_t nveMaxLines;
@property (nonatomic, assign) BOOL nveOverline;
@property (nonatomic, strong, nullable) NSColor *nveOverlineColor;
@end

/// `NSTextFieldCell` without its private text insets (2pt per side, 4pt when centered): sizes,
/// draws, and places the field editor on the same zero-inset layout the measurer uses.
@interface NveLabelCell : NSTextFieldCell
@end

NS_ASSUME_NONNULL_END
