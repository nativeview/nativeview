//! Reactive [`SplitViewController`] and [`use_split_view`] / [`try_use_split_view`] hooks.

use nativeview_reactive::{current_scope_id, try_use_context, LocalSignal, ScopeId, Signal};

use crate::view_ui::nav::BubbleOutcome;

use super::geometry::{
    compute_split_geometry, SplitBreakpoints, SplitColumn, SplitColumnVisibility,
    SplitColumnWidths, SplitLayoutGeometry, SplitLayoutStyle, SplitSizeClass,
};

/// Copyable reactive controller exposed via [`use_split_view`] / [`try_use_split_view`].
#[derive(Clone, Copy)]
pub struct SplitViewController {
    pub(super) has_content: bool,
    pub(super) has_inspector: bool,
    pub(super) widths: SplitColumnWidths,
    pub(super) breakpoints: SplitBreakpoints,
    pub(super) viewport_width: Signal<f32>,
    pub(super) visibility: LocalSignal<SplitColumnVisibility>,
    pub(super) style: LocalSignal<SplitLayoutStyle>,
    pub(super) sidebar_width: Signal<f32>,
    pub(super) content_width: Signal<f32>,
    pub(super) inspector_open: Signal<bool>,
    pub(super) inspector_width: Signal<f32>,
    pub(super) sidebar_overlay_open: Signal<bool>,
    pub(super) compact_column: LocalSignal<SplitColumn>,
    pub(super) rtl: Signal<bool>,
}

impl SplitViewController {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new_in_scope(
        scope: ScopeId,
        has_content: bool,
        has_inspector: bool,
        widths: SplitColumnWidths,
        breakpoints: SplitBreakpoints,
        visibility: SplitColumnVisibility,
        style: SplitLayoutStyle,
        inspector_open: bool,
        rtl_override: bool,
    ) -> Self {
        Self {
            has_content,
            has_inspector,
            widths,
            breakpoints,
            viewport_width: Signal::new_in_scope(scope, 1280.0),
            visibility: LocalSignal::new_in_scope(scope, visibility),
            style: LocalSignal::new_in_scope(scope, style),
            sidebar_width: Signal::new_in_scope(scope, widths.clamp_sidebar(widths.sidebar_ideal)),
            content_width: Signal::new_in_scope(scope, widths.clamp_content(widths.content_ideal)),
            inspector_open: Signal::new_in_scope(scope, has_inspector && inspector_open),
            inspector_width: Signal::new_in_scope(
                scope,
                widths.clamp_inspector(widths.inspector_ideal),
            ),
            sidebar_overlay_open: Signal::new_in_scope(scope, false),
            compact_column: LocalSignal::new_in_scope(scope, SplitColumn::Sidebar),
            rtl: Signal::new_in_scope(scope, rtl_override),
        }
    }

    fn detached() -> Self {
        Self::new_in_scope(
            current_scope_id(),
            false,
            false,
            SplitColumnWidths::default(),
            SplitBreakpoints::default(),
            SplitColumnVisibility::All,
            SplitLayoutStyle::Balanced,
            false,
            false,
        )
    }

    /// Returns the current [`SplitColumnVisibility`].
    #[inline]
    pub fn visibility(&self) -> SplitColumnVisibility {
        self.visibility.get()
    }

    /// Sets column visibility (`All`, `DoubleColumn`, or `DetailOnly`).
    #[inline]
    pub fn set_visibility(&self, visibility: SplitColumnVisibility) {
        self.visibility.set(visibility);
    }

    /// Toggles sidebar visibility (or slide-over overlay in tablet `Regular` size class).
    pub fn toggle_sidebar(&self) {
        match self.size_class() {
            SplitSizeClass::Compact => {
                let next = if self.compact_column.peek() == SplitColumn::Sidebar {
                    if self.has_content {
                        SplitColumn::Content
                    } else {
                        SplitColumn::Detail
                    }
                } else {
                    SplitColumn::Sidebar
                };
                self.compact_column.set(next);
            }
            SplitSizeClass::Regular if self.has_content => {
                let open = self.sidebar_overlay_open.peek();
                self.sidebar_overlay_open.set(!open);
            }
            _ => {
                let next = match self.visibility.peek() {
                    SplitColumnVisibility::All => {
                        if self.has_content {
                            SplitColumnVisibility::DoubleColumn
                        } else {
                            SplitColumnVisibility::DetailOnly
                        }
                    }
                    SplitColumnVisibility::DoubleColumn | SplitColumnVisibility::DetailOnly => {
                        SplitColumnVisibility::All
                    }
                };
                self.visibility.set(next);
            }
        }
    }

    /// Returns the active [`SplitLayoutStyle`].
    #[inline]
    pub fn style(&self) -> SplitLayoutStyle {
        self.style.get()
    }

    /// Updates [`SplitLayoutStyle`] (`Balanced` or `ProminentDetail`).
    #[inline]
    pub fn set_style(&self, style: SplitLayoutStyle) {
        self.style.set(style);
    }

    /// Returns the current measured viewport width (dp).
    #[inline]
    pub fn viewport_width(&self) -> f32 {
        self.viewport_width.get()
    }

    /// Updates the measured viewport width (dp).
    #[inline]
    pub fn set_viewport_width(&self, width: f32) {
        if width.is_finite() && width > 0.0 {
            self.viewport_width.set(width);
        }
    }

    /// Returns the current responsive [`SplitSizeClass`].
    #[inline]
    pub fn size_class(&self) -> SplitSizeClass {
        self.breakpoints.classify(self.viewport_width.get())
    }

    /// Returns the current sidebar target width (clamped to `[min, max]`).
    #[inline]
    pub fn sidebar_width(&self) -> f32 {
        self.sidebar_width.get()
    }

    /// Updates the sidebar width, clamping cleanly to `[sidebar_min, sidebar_max]`.
    #[inline]
    pub fn set_sidebar_width(&self, width: f32) {
        self.sidebar_width.set(self.widths.clamp_sidebar(width));
    }

    /// Returns the current middle content column width (clamped to `[min, max]`).
    #[inline]
    pub fn content_width(&self) -> f32 {
        self.content_width.get()
    }

    /// Updates the middle content column width, clamping cleanly to `[content_min, content_max]`.
    #[inline]
    pub fn set_content_width(&self, width: f32) {
        self.content_width.set(self.widths.clamp_content(width));
    }

    /// Returns `true` when the trailing inspector is open.
    #[inline]
    pub fn inspector_open(&self) -> bool {
        self.has_inspector && self.inspector_open.get()
    }

    /// Opens or closes the trailing inspector column.
    #[inline]
    pub fn set_inspector_open(&self, open: bool) {
        if self.has_inspector {
            self.inspector_open.set(open);
        }
    }

    /// Toggles the trailing inspector column.
    #[inline]
    pub fn toggle_inspector(&self) {
        if self.has_inspector {
            self.inspector_open.set(!self.inspector_open.peek());
        }
    }

    /// Returns the current trailing inspector width (clamped to `[min, max]`).
    #[inline]
    pub fn inspector_width(&self) -> f32 {
        self.inspector_width.get()
    }

    /// Updates the trailing inspector width, clamping cleanly to `[inspector_min, inspector_max]`.
    #[inline]
    pub fn set_inspector_width(&self, width: f32) {
        self.inspector_width.set(self.widths.clamp_inspector(width));
    }

    /// Returns whether the tablet slide-over sidebar overlay is open.
    #[inline]
    pub fn sidebar_overlay_open(&self) -> bool {
        self.sidebar_overlay_open.get()
    }

    /// Opens or closes the tablet slide-over sidebar overlay.
    #[inline]
    pub fn set_sidebar_overlay_open(&self, open: bool) {
        self.sidebar_overlay_open.set(open);
    }

    /// Returns the active column in compact phone-stack mode.
    #[inline]
    pub fn active_compact_column(&self) -> SplitColumn {
        self.compact_column.get()
    }

    /// Selects the active column in compact phone-stack mode (drilling forward or back).
    #[inline]
    pub fn select_compact_column(&self, column: SplitColumn) {
        let valid = match column {
            SplitColumn::Content if !self.has_content => SplitColumn::Detail,
            SplitColumn::Inspector => SplitColumn::Detail,
            other => other,
        };
        self.compact_column.set(valid);
    }

    /// Pops one level back in compact phone-stack mode (`Detail -> Content -> Sidebar`), returning
    /// `true` if handled or `false` when already at `Sidebar` (or if the split view was disposed).
    pub fn pop_compact_column(&self) -> bool {
        let Ok(cur) = self.compact_column.try_with_untracked(|&c| c) else {
            return false;
        };
        match cur {
            SplitColumn::Detail if self.has_content => {
                self.compact_column.try_set(SplitColumn::Content).is_ok()
            }
            SplitColumn::Detail | SplitColumn::Content => {
                self.compact_column.try_set(SplitColumn::Sidebar).is_ok()
            }
            SplitColumn::Sidebar | SplitColumn::Inspector => false,
        }
    }

    /// Computes live [`SplitLayoutGeometry`] tracking all reactive controller signals.
    pub fn geometry(&self) -> SplitLayoutGeometry {
        compute_split_geometry(
            self.viewport_width.get(),
            self.has_content,
            self.has_inspector,
            self.visibility.get(),
            self.style.get(),
            self.widths,
            self.breakpoints,
            self.sidebar_width.get(),
            self.content_width.get(),
            self.inspector_open.get(),
            self.inspector_width.get(),
            self.sidebar_overlay_open.get(),
            self.compact_column.get(),
            self.rtl.get(),
        )
    }

    /// Disposed-safe untracked snapshot of [`SplitLayoutGeometry`], returning `None` if disposed.
    pub(super) fn geometry_untracked(&self) -> Option<SplitLayoutGeometry> {
        Some(compute_split_geometry(
            self.viewport_width.try_peek().ok()?,
            self.has_content,
            self.has_inspector,
            self.visibility.try_with_untracked(|&v| v).ok()?,
            self.style.try_with_untracked(|&s| s).ok()?,
            self.widths,
            self.breakpoints,
            self.sidebar_width.try_peek().ok()?,
            self.content_width.try_peek().ok()?,
            self.inspector_open.try_peek().ok()?,
            self.inspector_width.try_peek().ok()?,
            self.sidebar_overlay_open.try_peek().ok()?,
            self.compact_column.try_with_untracked(|&c| c).ok()?,
            self.rtl.try_peek().ok()?,
        ))
    }

    /// Disposed-safe check whether Back would dismiss an active overlay or pop a compact column.
    pub(super) fn can_handle_back(&self) -> bool {
        let Some(g) = self.geometry_untracked() else {
            return false;
        };
        g.inspector_is_overlay
            || g.sidebar_is_overlay
            || (g.size_class == SplitSizeClass::Compact && g.compact_column != SplitColumn::Sidebar)
    }

    pub(super) fn handle_back(&self) -> BubbleOutcome {
        let Some(g) = self.geometry_untracked() else {
            return BubbleOutcome::PassThrough;
        };
        if g.inspector_is_overlay {
            let _ = self.inspector_open.try_set(false);
            return BubbleOutcome::Handled;
        }
        if g.sidebar_is_overlay {
            let _ = self.sidebar_overlay_open.try_set(false);
            return BubbleOutcome::Handled;
        }
        if g.size_class == SplitSizeClass::Compact && self.pop_compact_column() {
            return BubbleOutcome::Handled;
        }
        BubbleOutcome::PassThrough
    }
}

/// Returns the [`SplitViewController`] provided by the enclosing [`super::NavigationSplitView`],
/// falling back to a detached default controller if called outside a split view.
pub fn use_split_view() -> SplitViewController {
    try_use_split_view().unwrap_or_else(SplitViewController::detached)
}

/// Fallible variant of [`use_split_view`].
pub fn try_use_split_view() -> Option<SplitViewController> {
    try_use_context::<SplitViewController>()
}
