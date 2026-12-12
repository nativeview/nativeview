//! Menu tree representation and vertical row flattening for `nativeview-context-menu-skia`.

use nativeview_context_menu::{
    ContextMenuDeferredView, ContextMenuElementRef, ContextMenuItemsView, MAX_CONTEXT_MENU_DEPTH,
    MenuActionAttributes, MenuItemState, MenuSubmenuOptions,
};

/// Owned menu tree node inside an active Skia popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkiaMenuItem {
    /// Invocable action.
    Action {
        /// Action ID.
        id: u32,
        /// Primary label.
        title: String,
        /// Optional subtitle.
        subtitle: Option<String>,
        /// Attributes bitflags.
        attributes: MenuActionAttributes,
        /// Checkmark state.
        state: MenuItemState,
    },
    /// Submenu or inline section.
    Submenu {
        /// Submenu ID.
        id: u32,
        /// Submenu title.
        title: String,
        /// Options bitflags.
        options: MenuSubmenuOptions,
        /// Child entries.
        children: Vec<SkiaMenuItem>,
    },
    /// Visual separator.
    Separator,
    /// Unresolved deferred placeholder.
    Deferred {
        /// Deferred placeholder ID.
        deferred_id: u32,
    },
}

/// Flattened row laid out vertically inside the active popup panel.
#[derive(Debug, Clone, PartialEq)]
pub struct SkiaMenuRow {
    /// Vertical offset in popup-local logical px.
    pub y: f32,
    /// Row height in logical px.
    pub height: f32,
    /// Row payload.
    pub kind: SkiaMenuRowKind,
}

/// Kind of laid-out popup row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkiaMenuRowKind {
    /// Non-interactive title / inline section header.
    Header(String),
    /// Interactive back button when inside a nested submenu.
    Back,
    /// Visual separator line.
    Separator,
    /// Action leaf.
    Action {
        /// Action ID.
        id: u32,
        /// Title.
        title: String,
        /// Optional subtitle.
        subtitle: Option<String>,
        /// Attributes.
        attributes: MenuActionAttributes,
        /// Check state.
        state: MenuItemState,
    },
    /// Nested submenu trigger.
    Submenu {
        /// Submenu ID.
        id: u32,
        /// Submenu title.
        title: String,
        /// Destructive submenu flag.
        destructive: bool,
    },
    /// Pending deferred loading row.
    Deferred {
        /// Deferred ID.
        deferred_id: u32,
    },
}

impl SkiaMenuRowKind {
    /// Returns `true` when this row can be focused or clicked.
    #[inline]
    pub const fn is_interactive(&self) -> bool {
        match self {
            Self::Action { attributes, .. } => !attributes.is_disabled(),
            Self::Submenu { .. } | Self::Back => true,
            Self::Header(_) | Self::Separator | Self::Deferred { .. } => false,
        }
    }
}

pub(crate) fn active_level<'a>(root: &'a [SkiaMenuItem], path: &[u32]) -> &'a [SkiaMenuItem] {
    let mut cur = root;
    for &sub_id in path {
        if let Some(next) = find_sub(cur, sub_id) {
            cur = next;
        } else {
            break;
        }
    }
    cur
}

fn find_sub(items: &[SkiaMenuItem], target_id: u32) -> Option<&[SkiaMenuItem]> {
    for item in items {
        if let SkiaMenuItem::Submenu {
            id,
            options,
            children,
            ..
        } = item
        {
            if *id == target_id {
                return Some(children);
            }
            if options.is_display_inline()
                && let Some(found) = find_sub(children, target_id)
            {
                return Some(found);
            }
        }
    }
    None
}

pub(crate) fn flatten_skia_level(
    items: &[SkiaMenuItem],
    out: &mut Vec<SkiaMenuRow>,
    y: &mut f32,
    item_h: f32,
    sep_h: f32,
    max_chars: &mut usize,
) {
    for item in items {
        match item {
            SkiaMenuItem::Action {
                id,
                title,
                subtitle,
                attributes,
                state,
            } => {
                if attributes.is_hidden() {
                    continue;
                }
                *max_chars = (*max_chars).max(title.chars().count());
                let h = if subtitle.is_some() {
                    item_h + 14.0
                } else {
                    item_h
                };
                out.push(SkiaMenuRow {
                    y: *y,
                    height: h,
                    kind: SkiaMenuRowKind::Action {
                        id: *id,
                        title: title.clone(),
                        subtitle: subtitle.clone(),
                        attributes: *attributes,
                        state: *state,
                    },
                });
                *y += h;
            }
            SkiaMenuItem::Submenu {
                id,
                title,
                options,
                children,
            } => {
                if options.is_display_inline() {
                    if !out.is_empty()
                        && !matches!(
                            out.last(),
                            Some(SkiaMenuRow {
                                kind: SkiaMenuRowKind::Separator,
                                ..
                            })
                        )
                    {
                        out.push(SkiaMenuRow {
                            y: *y,
                            height: sep_h,
                            kind: SkiaMenuRowKind::Separator,
                        });
                        *y += sep_h;
                    }
                    if !title.is_empty() {
                        *max_chars = (*max_chars).max(title.chars().count());
                        out.push(SkiaMenuRow {
                            y: *y,
                            height: 24.0,
                            kind: SkiaMenuRowKind::Header(title.clone()),
                        });
                        *y += 24.0;
                    }
                    flatten_skia_level(children, out, y, item_h, sep_h, max_chars);
                    if !out.is_empty() {
                        out.push(SkiaMenuRow {
                            y: *y,
                            height: sep_h,
                            kind: SkiaMenuRowKind::Separator,
                        });
                        *y += sep_h;
                    }
                } else {
                    *max_chars = (*max_chars).max(title.chars().count());
                    out.push(SkiaMenuRow {
                        y: *y,
                        height: item_h,
                        kind: SkiaMenuRowKind::Submenu {
                            id: *id,
                            title: title.clone(),
                            destructive: options.is_destructive(),
                        },
                    });
                    *y += item_h;
                }
            }
            SkiaMenuItem::Separator => {
                if !out.is_empty()
                    && !matches!(
                        out.last(),
                        Some(SkiaMenuRow {
                            kind: SkiaMenuRowKind::Separator,
                            ..
                        })
                    )
                {
                    out.push(SkiaMenuRow {
                        y: *y,
                        height: sep_h,
                        kind: SkiaMenuRowKind::Separator,
                    });
                    *y += sep_h;
                }
            }
            SkiaMenuItem::Deferred { deferred_id } => {
                out.push(SkiaMenuRow {
                    y: *y,
                    height: item_h,
                    kind: SkiaMenuRowKind::Deferred {
                        deferred_id: *deferred_id,
                    },
                });
                *y += item_h;
            }
        }
    }
}

pub(crate) fn build_items(
    view: ContextMenuItemsView<'_>,
    deferred: Option<ContextMenuDeferredView<'_>>,
    pending: &mut Vec<u32>,
    visited_deferred: &mut Vec<u32>,
    depth: usize,
) -> Vec<SkiaMenuItem> {
    if depth > MAX_CONTEXT_MENU_DEPTH {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(view.len());
    for elem in view.iter() {
        match elem {
            ContextMenuElementRef::Action {
                id,
                title,
                subtitle,
                attributes,
                state,
                ..
            } => {
                if !attributes.is_hidden() {
                    out.push(SkiaMenuItem::Action {
                        id,
                        title: title.to_owned(),
                        subtitle: subtitle.map(str::to_owned),
                        attributes,
                        state,
                    });
                }
            }
            ContextMenuElementRef::Submenu {
                id,
                title,
                options,
                children,
                ..
            } => {
                let kids = build_items(children, deferred, pending, visited_deferred, depth + 1);
                out.push(SkiaMenuItem::Submenu {
                    id,
                    title: title.to_owned(),
                    options,
                    children: kids,
                });
            }
            ContextMenuElementRef::Separator => out.push(SkiaMenuItem::Separator),
            ContextMenuElementRef::Deferred { deferred_id } => {
                if visited_deferred.contains(&deferred_id) {
                    continue;
                }
                if let Some(resolved) = deferred.and_then(|d| d.find(deferred_id)) {
                    visited_deferred.push(deferred_id);
                    out.extend(build_items(
                        resolved,
                        deferred,
                        pending,
                        visited_deferred,
                        depth + 1,
                    ));
                    visited_deferred.pop();
                } else {
                    if !pending.contains(&deferred_id) {
                        pending.push(deferred_id);
                    }
                    out.push(SkiaMenuItem::Deferred { deferred_id });
                }
            }
        }
    }
    out
}
