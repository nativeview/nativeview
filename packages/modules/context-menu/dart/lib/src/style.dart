/// Pure-Dart style resolution for `nv.context_menu`, derived from single-source [NvContextMenuPolicy].
library;

import 'nv_context_menu_policy.generated.dart';

/// Minimum menu surface width in logical px from [NvContextMenuPolicy].
double get nvContextMenuMinWidth => NvContextMenuPolicy.contextMenuMinWidthPx.toDouble();

/// Maximum menu surface width in logical px from [NvContextMenuPolicy].
double get nvContextMenuMaxWidth => NvContextMenuPolicy.contextMenuMaxWidthPx.toDouble();

/// Default single-line menu item row height in logical px from [NvContextMenuPolicy].
double get nvContextMenuItemHeight => NvContextMenuPolicy.contextMenuItemHeightPx.toDouble();

/// Touch single-line menu item row height in logical px from [NvContextMenuPolicy].
double get nvContextMenuTouchItemHeight => NvContextMenuPolicy.contextMenuTouchItemHeightPx.toDouble();

/// Default separator height in logical px from [NvContextMenuPolicy].
double get nvContextMenuSeparatorHeight => NvContextMenuPolicy.contextMenuSeparatorHeightPx.toDouble();

/// Default corner radius in logical px from [NvContextMenuPolicy].
double get nvContextMenuCornerRadius => NvContextMenuPolicy.contextMenuCornerRadiusPx.toDouble();

/// Vertical surface padding in logical px from [NvContextMenuPolicy].
double get nvContextMenuPaddingY => NvContextMenuPolicy.contextMenuPaddingYPx.toDouble();

/// Horizontal item padding in logical px from [NvContextMenuPolicy].
double get nvContextMenuPaddingX => NvContextMenuPolicy.contextMenuPaddingXPx.toDouble();

/// Minimum viewport edge margin in logical px from [NvContextMenuPolicy].
double get nvContextMenuViewportMargin => NvContextMenuPolicy.contextMenuViewportMarginPx.toDouble();

/// Default touch long-press trigger duration in ms from [NvContextMenuPolicy].
int get nvContextMenuLongPressMs => NvContextMenuPolicy.contextMenuLongPressMs;

/// Default preview corner radius in logical px from [NvContextMenuPolicy].
double get nvContextMenuPreviewDefaultRadius => NvContextMenuPolicy.contextMenuPreviewDefaultRadiusPx.toDouble();

/// Disabled opacity multiplier (`[0.0, 1.0]`) from [NvContextMenuPolicy].
double get nvContextMenuDisabledAlpha => NvContextMenuPolicy.contextMenuDisabledAlphaPct / 100.0;

/// Scheme-aware menu background RGBA word from [NvContextMenuPolicy].
int nvContextMenuBgRgba({bool dark = false}) =>
    dark ? NvContextMenuPolicy.contextMenuDarkBgRgba : NvContextMenuPolicy.contextMenuBgRgba;

/// Scheme-aware menu border RGBA word from [NvContextMenuPolicy].
int nvContextMenuBorderRgba({bool dark = false}) =>
    dark ? NvContextMenuPolicy.contextMenuDarkBorderRgba : NvContextMenuPolicy.contextMenuBorderRgba;

/// Scheme-aware primary item text RGBA word from [NvContextMenuPolicy].
int nvContextMenuTextRgba({bool dark = false}) =>
    dark ? NvContextMenuPolicy.contextMenuDarkTextRgba : NvContextMenuPolicy.contextMenuTextRgba;

/// Scheme-aware subtitle text RGBA word from [NvContextMenuPolicy].
int nvContextMenuSubtitleRgba({bool dark = false}) =>
    dark ? NvContextMenuPolicy.contextMenuDarkSubtitleRgba : NvContextMenuPolicy.contextMenuSubtitleRgba;

/// Scheme-aware hovered row background RGBA word from [NvContextMenuPolicy].
int nvContextMenuHoverBgRgba({bool dark = false}) =>
    dark ? NvContextMenuPolicy.contextMenuDarkHoverBgRgba : NvContextMenuPolicy.contextMenuHoverBgRgba;

/// Scheme-aware destructive foreground RGBA word from [NvContextMenuPolicy].
int nvContextMenuDestructiveRgba({bool dark = false}) =>
    dark ? NvContextMenuPolicy.contextMenuDarkDestructiveRgba : NvContextMenuPolicy.contextMenuDestructiveRgba;

/// Scheme-aware separator rule RGBA word from [NvContextMenuPolicy].
int nvContextMenuSeparatorRgba({bool dark = false}) =>
    dark ? NvContextMenuPolicy.contextMenuDarkSeparatorRgba : NvContextMenuPolicy.contextMenuSeparatorRgba;

/// Scheme-aware touch backdrop dimming RGBA word from [NvContextMenuPolicy].
int nvContextMenuBackdropRgba({bool dark = false}) =>
    dark ? NvContextMenuPolicy.contextMenuDarkBackdropRgba : NvContextMenuPolicy.contextMenuBackdropRgba;
