import NativeViewHost

/// Single-source `CONTEXT_MENU_POLICY` geometry, timing, and RGBA palette accessors for Swift.
public enum NvContextMenuStylePolicy {
    public static var minWidthPx: Double { Double(NvContextMenuPolicy.contextMenuMinWidthPx) }
    public static var maxWidthPx: Double { Double(NvContextMenuPolicy.contextMenuMaxWidthPx) }
    public static var itemHeightPx: Double { Double(NvContextMenuPolicy.contextMenuItemHeightPx) }
    public static var touchItemHeightPx: Double { Double(NvContextMenuPanelPolicy.contextMenuTouchItemHeightPx) }
    public static var separatorHeightPx: Double { Double(NvContextMenuPolicy.contextMenuSeparatorHeightPx) }
    public static var cornerRadiusPx: Double { Double(NvContextMenuPanelPolicy.contextMenuCornerRadiusPx) }
    public static var paddingYPx: Double { Double(NvContextMenuPolicy.contextMenuPaddingYPx) }
    public static var paddingXPx: Double { Double(NvContextMenuPolicy.contextMenuPaddingXPx) }
    public static var viewportMarginPx: Double { Double(NvContextMenuPolicy.contextMenuViewportMarginPx) }
    public static var longPressMs: Int { NvContextMenuPanelPolicy.contextMenuLongPressMs }
    public static var previewDefaultRadiusPx: Double { Double(NvContextMenuPanelPolicy.contextMenuPreviewDefaultRadiusPx) }
    public static var bgColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuBgRgba)) }
    public static var borderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuBorderRgba)) }
    public static var textColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuTextRgba)) }
    public static var subtitleColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPolicy.contextMenuSubtitleRgba)) }
    public static var hoverBgColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuHoverBgRgba)) }
    public static var destructiveColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPolicy.contextMenuDestructiveRgba)) }
    public static var separatorColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuSeparatorRgba)) }
    public static var backdropColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuBackdropRgba)) }
    public static var darkBgColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuDarkBgRgba)) }
    public static var darkBorderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuDarkBorderRgba)) }
    public static var darkTextColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuDarkTextRgba)) }
    public static var darkSubtitleColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPolicy.contextMenuDarkSubtitleRgba)) }
    public static var darkHoverBgColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuDarkHoverBgRgba)) }
    public static var darkDestructiveColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPolicy.contextMenuDarkDestructiveRgba)) }
    public static var darkSeparatorColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuDarkSeparatorRgba)) }
    public static var darkBackdropColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvContextMenuPanelPolicy.contextMenuDarkBackdropRgba)) }
    public static var disabledAlpha: Double { Double(NvContextMenuPolicy.contextMenuDisabledAlphaPct) / 100.0 }
}
