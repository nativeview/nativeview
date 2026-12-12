//! Terminal (`TuiTableSystem`) leaf for `nativeview-context-menu` (`nv.context_menu`).
//!
//! Renders an interactive bordered popup menu onto [`TuiPainter`] using the shared light/dark
//! palette from [`nativeview_context_menu::policy`] with keyboard navigation (`ArrowUp`,
//! `ArrowDown`, `ArrowRight`, `ArrowLeft`, `Home`, `End`, `Enter`, `Space`, `Escape`), nested
//! submenus, tri-state checkmarks (`✓`, `−`), destructive highlighting, and live deferred item
//! resolution. Defers cleanly (`return false`) when closed so underlying node content renders
//! untouched.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod state;

use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_tui::{
    BorderGlyphs, CellAttrs, CellRect, TuiPainter, TuiTableRegistry, TuiTableSystem,
    contrasting_ink, ensure_min_contrast, rgba_to_color,
};
use nativeview_compositor::CompositorTableSystem;
use nativeview_context_menu::policy::{
    menu_bg_color, menu_border_color, menu_destructive_color, menu_hover_bg_color,
    menu_subtitle_color, menu_text_color,
};
use nativeview_context_menu::{ContextMenu, MenuItemState};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

pub use state::{ContextMenuTuiState, TuiMenuItem, TuiMenuRow};

/// [`TuiTableSystem`] plugin painting open [`ContextMenu`] popups on terminal grids.
#[derive(Debug, Default, Clone)]
pub struct ContextMenuTuiSystem {
    active: Arc<Mutex<Option<ContextMenuTuiState>>>,
}

impl ContextMenuTuiSystem {
    /// Creates a new [`ContextMenuTuiSystem`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens the context menu attached to `node`.
    pub fn open(
        &self,
        store: &NodeStore,
        node: NodeId,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        let Some(state) = ContextMenuTuiState::open(store, node, surface, timestamp, events) else {
            return false;
        };
        *self.active.lock().unwrap_or_else(|e| e.into_inner()) = Some(state);
        true
    }

    /// Returns `true` when a TUI context menu is currently open.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Refreshes an open popup from `store` (e.g. after `deferred_resolution` updates).
    pub fn sync_from_store(&self, store: &NodeStore) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.as_mut()
            && !st.sync_from_store(store)
        {
            *guard = None;
        }
    }

    /// Refreshes an open popup from `store` and emits any newly introduced `DeferredRequest`s
    /// (or `WillClose`/`DidClose` if disabled/detached).
    pub fn sync_from_store_with_events(
        &self,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.as_mut()
            && !st.sync_from_store_with_events(store, surface, timestamp, events)
        {
            *guard = None;
        }
    }

    /// Routes keyboard input to the open TUI context menu.
    pub fn handle_key(
        &self,
        key: &str,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(st) = guard.as_mut() else {
            return false;
        };
        if !st.handle_key(key, surface, timestamp, events) {
            *guard = None;
        }
        true
    }
}

impl CompositorTableSystem for ContextMenuTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        ContextMenu::slot()
    }
}

impl TuiTableSystem for ContextMenuTuiSystem {
    fn paint(&self, _store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let st = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            match guard.as_ref() {
                Some(s) if s.node == node => s.clone(),
                _ => return false,
            }
        };
        let (w, h) = (painter.width(), painter.height());
        if w < 6 || h < 3 {
            return false;
        }
        let is_dark = painter.is_dark_color_scheme();
        let bg = rgba_to_color(menu_bg_color(is_dark));
        let border = ensure_min_contrast(rgba_to_color(menu_border_color(is_dark)), bg, 3.0);
        let text = ensure_min_contrast(rgba_to_color(menu_text_color(is_dark)), bg, 4.5);
        let muted = ensure_min_contrast(rgba_to_color(menu_subtitle_color(is_dark)), bg, 3.0);
        let destructive = ensure_min_contrast(rgba_to_color(menu_destructive_color(is_dark)), bg, 4.5);
        let hover_bg = rgba_to_color(menu_hover_bg_color(is_dark));
        let hover_ink = contrasting_ink(hover_bg);

        let box_h = (st.rows.len() as u16 + 2).min(h);
        let popup_rect = CellRect::new(0, 0, w, box_h);
        painter.fill_rect(popup_rect, bg);
        painter.stroke_border(popup_rect, BorderGlyphs::ROUNDED, border, CellAttrs::NONE);

        let inner_w = popup_rect.width.saturating_sub(2);
        let visible_rows = usize::from(popup_rect.height.saturating_sub(2));
        let scroll_offset = if visible_rows == 0 || st.rows.len() <= visible_rows {
            0
        } else {
            let active = st.active_row.unwrap_or(0);
            let max_scroll = st.rows.len() - visible_rows;
            active.saturating_sub(visible_rows / 2).min(max_scroll)
        };
        for (vis_idx, (row_idx, row)) in st
            .rows
            .iter()
            .enumerate()
            .skip(scroll_offset)
            .take(visible_rows)
            .enumerate()
        {
            let y = 1 + vis_idx as u16;
            let is_active = st.active_row == Some(row_idx) && row.is_focusable();
            let row_rect = CellRect::new(1, y, inner_w, 1);
            if is_active {
                painter.fill_rect(row_rect, hover_bg);
            }
            match row {
                TuiMenuRow::Header(title) => {
                    painter.with_clip(row_rect, |p| {
                        p.draw_text(2, y, title, muted, CellAttrs::BOLD);
                    });
                }
                TuiMenuRow::Back => {
                    let fg = if is_active { hover_ink } else { text };
                    painter.with_clip(row_rect, |p| {
                        p.draw_text(2, y, "\u{2039} Back", fg, CellAttrs::BOLD);
                    });
                }
                TuiMenuRow::Separator => {
                    for x in 1..popup_rect.width.saturating_sub(1) {
                        painter.put_char(x, y, '\u{2500}', border, None, CellAttrs::NONE);
                    }
                }
                TuiMenuRow::Action {
                    title,
                    attributes,
                    state,
                    ..
                } => {
                    let disabled = attributes.is_disabled();
                    let fg = if disabled {
                        muted
                    } else if is_active {
                        hover_ink
                    } else if attributes.is_destructive() {
                        destructive
                    } else {
                        text
                    };
                    let attrs = if disabled {
                        CellAttrs::DIM
                    } else if is_active {
                        CellAttrs::BOLD
                    } else {
                        CellAttrs::NONE
                    };
                    let marker = match state {
                        MenuItemState::On => '\u{2713}',
                        MenuItemState::Mixed => '\u{2212}',
                        MenuItemState::Off => ' ',
                    };
                    painter.put_char(2, y, marker, fg, None, attrs);
                    if inner_w > 3 {
                        let label_rect = CellRect::new(4, y, inner_w - 3, 1);
                        painter.with_clip(label_rect, |p| {
                            p.draw_text(4, y, title, fg, attrs);
                        });
                    }
                }
                TuiMenuRow::Submenu {
                    title,
                    destructive: is_destr,
                    ..
                } => {
                    let fg = if is_active {
                        hover_ink
                    } else if *is_destr {
                        destructive
                    } else {
                        text
                    };
                    let attrs = if is_active { CellAttrs::BOLD } else { CellAttrs::NONE };
                    if inner_w > 4 {
                        let label_rect = CellRect::new(4, y, inner_w - 4, 1);
                        painter.with_clip(label_rect, |p| {
                            p.draw_text(4, y, title, fg, attrs);
                        });
                    }
                    painter.put_char(
                        popup_rect.width.saturating_sub(2),
                        y,
                        '\u{25B8}',
                        fg,
                        None,
                        attrs,
                    );
                }
                TuiMenuRow::Deferred { .. } => {
                    painter.with_clip(row_rect, |p| {
                        p.draw_text(4, y, "Loading\u{2026}", muted, CellAttrs::DIM);
                    });
                }
            }
        }
        true
    }
}

/// Registers [`ContextMenuTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(ContextMenuTuiSystem::new());
}

#[cfg(test)]
mod tests;
